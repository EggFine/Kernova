//! Tracked changes: whether what is typed is marked as one, how they show,
//! which there are, and going through them to accept or reject them.

use super::{Editor, EditorEvent, Selection, per_block::PerBlock};
use crate::layout::{Look, Markup, Moves};
use gpui_kit::{App, Bounds, Context, Pixels, Point, Window, px};
use kernova_document::{
    Author, Block, Changes, EditError, Origin, Paragraph, Position, Range, Shown, Stamp, StoryId,
    TrackedChange, TrackedKind, TrackedRange, Tx,
};
use std::cmp::Ordering;
use std::rc::Rc;

/// What the editor keeps about tracked changes.
pub(super) struct Tracking {
    /// Says who writes here, and when it is.
    writer: Rc<dyn Fn(&App) -> Stamp>,
    /// The tracked changes on each block of the body, while it has any.
    by_block: Option<PerBlock<Vec<TrackedRange>>>,
    /// All of them: those of the body, and those of the headers and footers.
    changes: Rc<[TrackedChange]>,
    /// The one the pointer is on.
    hovered: Option<TrackedChange>,
    /// Whether the notes about what was formatted anew are off.
    hides_formatting: bool,
}

impl Default for Tracking {
    fn default() -> Self {
        let no_one = |_: &App| Stamp {
            author: Author::from("作者"),
            at: None,
        };
        Tracking {
            writer: Rc::new(no_one),
            by_block: None,
            changes: Rc::default(),
            hovered: None,
            hides_formatting: false,
        }
    }
}

/// Who the changes of an AI are by.
const AGENT: &str = "AI 助手";

/// What is accepted or rejected at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// One change.
    One(TrackedChange),
    /// What is selected of them, or the one the cursor is at.
    Selected,
    /// Every one in the document.
    All,
}

/// A paragraph's text as it shows, and where that is in the paragraph.
pub(super) struct ShownParagraph {
    pub text: String,
    /// None if all of it shows.
    places: Option<Shown>,
}

impl ShownParagraph {
    /// Where an offset in the paragraph's text shows.
    pub fn shown_at(&self, offset: usize) -> usize {
        (self.places.as_ref()).map_or(offset, |places| places.shown_offset(offset))
    }

    /// The offset in the paragraph's text of one in what shows.
    pub fn offset_of(&self, shown: usize) -> usize {
        (self.places.as_ref()).map_or(shown, |places| places.offset_of(shown))
    }
}

fn tracked_on(block: &Block) -> Vec<TrackedRange> {
    let paragraph = block.as_paragraph();
    paragraph.map_or_else(Vec::new, Paragraph::tracked_ranges)
}

/// Which of two changes to the same text is on top: what was taken out says
/// more than who had put it in, and either more than how it looks.
fn is_over(kind: TrackedKind) -> u8 {
    match kind {
        TrackedKind::Deleted | TrackedKind::MovedAway => 3,
        TrackedKind::Inserted | TrackedKind::MovedHere => 2,
        TrackedKind::Formatted => 1,
        TrackedKind::ParagraphFormatted => 0,
    }
}

impl Editor {
    /// Tells who writes here: whose name and time tracked changes get.
    pub fn set_writer(&mut self, writer: impl Fn(&App) -> Stamp + 'static) {
        self.tracking.writer = Rc::new(writer);
    }

    pub(super) fn writer(&self, cx: &App) -> Stamp {
        (self.tracking.writer)(cx)
    }

    /// Whose name the changes of an AI get.
    pub(super) fn agent(&self, cx: &App) -> Stamp {
        Stamp {
            author: Author::from(AGENT),
            ..self.writer(cx)
        }
    }

    /// Whether what is changed is marked as a tracked change.
    pub fn tracks_changes(&self) -> bool {
        self.doc.settings().track_changes
    }

    /// Starts or stops tracking changes. As in Word that is no edit to undo,
    /// though it is in the file.
    pub fn track_changes(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tracks_changes() == on {
            return;
        }
        self.commit_composition();
        let turn = |tx: &mut Tx<'_>| tx.update_settings(|settings| settings.track_changes = on);
        match self.doc.edit(Origin::User, turn) {
            Ok((_, transaction)) => {
                let changes = transaction.changes(&self.doc);
                self.saved = None;
                self.last_typing = None;
                self.changed(changes, window, cx);
                cx.notify();
            }
            Err(error) => log::warn!("could not track changes: {error}"),
        }
    }

    /// How tracked changes show, and in whose colours.
    pub fn tracked_look(&self) -> &Look {
        &self.look
    }

    /// How tracked changes show.
    pub fn markup(&self) -> Markup {
        self.look.markup
    }

    pub fn set_markup(&mut self, markup: Markup, window: &mut Window, cx: &mut Context<Self>) {
        if self.look.markup == markup {
            return;
        }
        self.commit_composition();
        let shows_other_text = self.look.markup.view() != markup.view();
        self.look.markup = markup;
        self.tracking.hovered = None;
        if shows_other_text {
            self.pending = None;
            self.goal_x = None;
            self.autoscroll = true;
            self.find_matches();
            window.notify_text_selection_changed(&self.focus_handle);
        }
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    /// Whether notes beside the pages say what was formatted anew, while all
    /// of the tracked changes show.
    pub fn shows_formatting_changes(&self) -> bool {
        !self.tracking.hides_formatting
    }

    pub fn show_formatting_changes(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.tracking.hides_formatting = !shown;
        cx.notify();
    }

    /// The changes of the body that notes beside the pages are about.
    pub(super) fn noted_changes(&self) -> impl Iterator<Item = &TrackedChange> {
        let are_shown = self.look.markup == Markup::All && self.shows_formatting_changes();
        self.tracking.changes.iter().filter(move |change| {
            let is_formatting = matches!(
                change.kind,
                TrackedKind::Formatted | TrackedKind::ParagraphFormatted
            );
            are_shown
                && is_formatting
                && self.doc.story_of(change.range.start.block) == Some(StoryId::BODY)
        })
    }

    pub(super) fn has_notes(&self) -> bool {
        self.noted_changes().next().is_some()
    }

    /// Whether a point in the window is on a line beside what changed, which
    /// a click on turns all of the markup on and off.
    pub(super) fn is_on_change_bar(&self, at: Point<Pixels>) -> bool {
        if !self.look.markup.shows_bars()
            || self.tracking.changes.is_empty()
            || !self.viewport.contains(&at)
        {
            return false;
        }
        let Some(layout) = self.layout.as_ref() else {
            return false;
        };
        let (page, at) = self.on_page(layout, self.to_content(at));
        let (x, bars) = layout.pages[page].change_bars();
        let near = px(5.) / self.zoom();
        at.x > x - near && at.x < x + near && bars.iter().any(|bar| bar.contains(&at.y))
    }

    /// Whether the text shows as it was before the changes, which nothing
    /// can be typed in.
    pub fn shows_original(&self) -> bool {
        self.look.markup == Markup::Original
    }

    /// A paragraph's text as it shows.
    pub(super) fn shown_paragraph(&self, block: kernova_document::BlockId) -> ShownParagraph {
        let Some(paragraph) = self.doc.paragraph(block) else {
            return ShownParagraph {
                text: String::new(),
                places: None,
            };
        };
        match self.look.markup.view().filter(|_| paragraph.has_tracked()) {
            Some(view) => {
                let shown = paragraph.shown(view);
                ShownParagraph {
                    text: shown.paragraph.text(),
                    places: Some(shown),
                }
            }
            None => ShownParagraph {
                text: paragraph.text(),
                places: None,
            },
        }
    }

    /// Whether a paragraph shows as one with the next.
    pub(super) fn shows_on(&self, block: kernova_document::BlockId) -> bool {
        let view = self.look.markup.view();
        view.is_some_and(|view| self.doc.runs_on(block, view))
    }

    /// Finds the tracked changes of a document that took the place of
    /// another, and who made them.
    pub(super) fn find_tracked(&mut self) {
        self.tracking.by_block = None;
        self.tracking.changes = Rc::default();
        self.tracking.hovered = None;
        for (_, paragraph) in self.doc.all_paragraphs() {
            self.look.authors.meet_all(paragraph);
        }
        for table in self.doc.tables().values() {
            self.look.authors.meet_rows(table);
        }
        self.look.moves = Moves::default();
        if self.doc.has_tracked_changes() {
            self.tracking.by_block = Some(PerBlock::new(&self.doc, tracked_on));
            self.line_up_tracked();
        }
    }

    /// Lines the tracked changes up again after the document changed.
    pub(super) fn follow_tracked(&mut self, changes: &Changes) {
        self.tracking.hovered = None;
        let blocks = self.doc.blocks();
        let touched = changes.blocks.iter().flat_map(|replaced| {
            // Where they were before later replacements, which is near enough
            // to see whether there is anything to do at all.
            let end = (replaced.index + replaced.inserted).min(blocks.len());
            &blocks[replaced.index.min(end)..end]
        });
        let is_tracked = |paragraph: &Paragraph| paragraph.has_tracked();
        let mut has_new = false;
        for paragraph in touched.filter_map(Block::as_paragraph) {
            if is_tracked(paragraph) {
                has_new = true;
                self.look.authors.meet_all(paragraph);
            }
        }
        for table in &changes.tables {
            if let Some(table) = self.doc.table(*table) {
                has_new |= table.rows.iter().any(|row| !row.tracked.is_empty());
                self.look.authors.meet_rows(table);
            }
        }
        for story in &changes.stories {
            for block in self.doc.story(*story).unwrap_or_default() {
                if let Some(paragraph) = block.as_paragraph().filter(|p| is_tracked(p)) {
                    has_new = true;
                    self.look.authors.meet_all(paragraph);
                }
            }
        }
        match &mut self.tracking.by_block {
            Some(by_block) => by_block.update(&self.doc, changes, tracked_on),
            None if has_new || changes.blocks.len() > 1 && self.doc.has_tracked_changes() => {
                self.tracking.by_block = Some(PerBlock::new(&self.doc, tracked_on));
            }
            None => return,
        }
        self.line_up_tracked();
    }

    fn line_up_tracked(&mut self) {
        let Some(by_block) = &self.tracking.by_block else {
            return;
        };
        let blocks = self.doc.blocks().iter().map(|block| block.id);
        let of_body = (blocks.zip(by_block.iter()))
            .filter(|(_, ranges)| !ranges.is_empty())
            .map(|(block, ranges)| (block, ranges.clone()));
        let of_stories = self.doc.stories().flat_map(|(id, _)| {
            let blocks = self.doc.story(id).unwrap_or_default().iter();
            blocks.map(|block| (block.id, tracked_on(block)))
        });
        let of_stories = of_stories.filter(|(_, ranges)| !ranges.is_empty());
        let changes = self.doc.tracked_changes_in(of_body.chain(of_stories));
        if changes.is_empty() {
            self.tracking.by_block = None;
        }
        self.look.moves = Moves::of(&changes);
        self.tracking.changes = changes.into();
    }

    /// The tracked changes, those of the body first, in the order of the
    /// text.
    pub fn tracked_changes(&self) -> Rc<[TrackedChange]> {
        self.tracking.changes.clone()
    }

    /// The tracked change on the text the cursor is at, or on what is
    /// selected: of several the one on top.
    pub fn change_here(&self) -> Option<TrackedChange> {
        let (start, end) = self.ordered_selection();
        self.change_between(start, end, false)
    }

    /// Whether there are any on what is selected.
    pub fn has_changes_selected(&self) -> bool {
        let (start, end) = self.ordered_selection();
        let is_before = |a: Position, b: Position| self.doc.compare(a, b) == Some(Ordering::Less);
        let mut changes = self.tracking.changes.iter();
        !self.selection.is_collapsed()
            && changes.any(|change| {
                is_before(change.range.start, end) && is_before(start, change.range.end)
            })
    }

    /// The one on top of those on all the text between two positions; with
    /// `on_text`, only of those that are on text, and not on the paragraph.
    fn change_between(
        &self,
        start: Position,
        end: Position,
        on_text: bool,
    ) -> Option<TrackedChange> {
        let is_after = |a: Position, b: Position| self.doc.compare(a, b) == Some(Ordering::Greater);
        let changes = self.tracking.changes.iter().filter(|change| {
            let is_on_text = change.kind != TrackedKind::ParagraphFormatted;
            (is_on_text || !on_text)
                && !is_after(change.range.start, start)
                && !is_after(end, change.range.end)
        });
        changes.max_by_key(|change| is_over(change.kind)).cloned()
    }

    /// The change the pointer is on, if any.
    pub fn hovered_change(&self) -> Option<&TrackedChange> {
        self.tracking.hovered.as_ref()
    }

    /// Follows the pointer to the change it is on.
    pub(super) fn hover_change(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.tracking.changes.is_empty() || self.look.markup != Markup::All {
            return;
        }
        let hovered = at.and_then(|at| self.change_at(at));
        if hovered != self.tracking.hovered {
            self.tracking.hovered = hovered;
            cx.emit(EditorEvent::ChangeHovered);
        }
    }

    /// The change on the character at a point of the window, or else on the
    /// row of a table there.
    fn change_at(&self, at: Point<Pixels>) -> Option<TrackedChange> {
        let on_text = self.character_at(at);
        let on_text = on_text.and_then(|(start, end)| self.change_between(start, end, true));
        on_text.or_else(|| self.row_change_at(at))
    }

    fn row_change_at(&self, at: Point<Pixels>) -> Option<TrackedChange> {
        if !self.viewport.contains(&at) {
            return None;
        }
        let layout = self.layout.as_ref()?;
        let (page, at) = self.on_page(layout, self.to_content(at));
        let block = self.text_view()?.tracked_cell_at(page, at)?;
        let end = Position::new(block, self.doc.paragraph(block)?.len());
        self.change_between(Position::new(block, 0), end, true)
    }

    /// The other end of what was moved, for one.
    pub fn other_end(&self, change: &TrackedChange) -> Option<TrackedChange> {
        let id = change.moved?;
        let mut changes = self.tracking.changes.iter();
        let other = changes.find(|other| other.moved == Some(id) && other.kind != change.kind);
        other.cloned()
    }

    /// Where in the window the text of a change is that shows: its part on
    /// the line nearest to a point.
    pub fn place_of_change(
        &self,
        change: &TrackedChange,
        near: Point<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let text = self.text_view()?;
        let pages = self.visible_pages(layout);
        let rects = text.range_rects(change.range.start, change.range.end, pages);
        let in_window = rects.into_iter().map(|(page, rect)| {
            let corner = self.page_in_window(layout, page);
            let size = rect.size.map(|side| side * self.zoom());
            Bounds::new(corner + rect.origin * self.zoom(), size)
        });
        let nearest = in_window.min_by(|a, b| {
            let far = |rect: &Bounds<Pixels>| {
                let x = (rect.left() - near.x).max(near.x - rect.right());
                let y = (rect.top() - near.y).max(near.y - rect.bottom());
                f32::from(x).max(0.).hypot(f32::from(y).max(0.))
            };
            far(a).total_cmp(&far(b))
        });
        // An empty cell has no text to have a place.
        nearest.or_else(|| self.window_caret(change.range.start))
    }

    /// Accepts or rejects changes, and goes to the next one if it was one
    /// that the cursor is at. Returns whether there was anything to do.
    pub fn resolve_changes(
        &mut self,
        which: Resolved,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.commit_composition();
        let which = match which {
            Resolved::Selected if self.selection.is_collapsed() => match self.change_here() {
                Some(change) => Resolved::One(change),
                None => return false,
            },
            which => which,
        };
        if self.tracking.changes.is_empty() {
            return false;
        }
        let before = self.tracking.changes.clone();
        let (start, end) = self.ordered_selection();
        self.make_untracked(window, cx, |tx| match (&which, accept) {
            (Resolved::One(change), true) => tx.accept(change),
            (Resolved::One(change), false) => tx.reject(change),
            (Resolved::Selected, true) => tx.accept_in(Range::new(start, end)),
            (Resolved::Selected, false) => tx.reject_in(Range::new(start, end)),
            (Resolved::All, true) => tx.accept_all(),
            (Resolved::All, false) => tx.reject_all(),
        });
        before != self.tracking.changes
    }

    /// An edit that is never marked as a tracked change, after which the
    /// selection is on the same text.
    fn make_untracked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    ) {
        if let Err(error) = self.make_edit(Origin::User, None, None, window, cx, f) {
            log::warn!("could not accept or reject a change: {error}");
        }
    }

    /// Selects the next change after the selection, or the one before it.
    /// After the last comes the first. Returns whether there is any.
    pub fn step_change(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.commit_composition();
        let changes = self.tracked_changes();
        let Some(last) = changes.len().checked_sub(1) else {
            return false;
        };
        let (start, end) = self.ordered_selection();
        // The body comes before the texts beside it.
        let place = |at: Position| match self.doc.story_of(at.block) {
            Some(StoryId::BODY) | None => (0, 0),
            Some(story) => (
                1,
                self.doc
                    .stories()
                    .position(|(id, _)| id == story)
                    .unwrap_or(0),
            ),
        };
        let order = |a: Position, b: Position| {
            place(a)
                .cmp(&place(b))
                .then_with(|| self.doc.compare(a, b).unwrap_or(Ordering::Equal))
        };
        let is_selected =
            |change: &TrackedChange| (change.range.start, change.range.end) == (start, end);
        let selected = changes.iter().position(is_selected);
        let next = match (selected, forward) {
            (Some(at), true) => (at < last).then_some(at + 1),
            (Some(at), false) => at.checked_sub(1),
            (None, true) => changes
                .iter()
                .position(|change| order(change.range.start, start) != Ordering::Less),
            (None, false) => changes
                .iter()
                .rposition(|change| order(change.range.end, end) != Ordering::Greater),
        };
        let next = next.unwrap_or(if forward { 0 } else { last });
        self.go_to_change(&changes[next], window, cx);
        true
    }

    /// Selects the text a change is on, and scrolls there.
    pub fn go_to_change(
        &mut self,
        change: &TrackedChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let story = self.doc.story_of(change.range.start.block);
        let story = story.unwrap_or(StoryId::BODY);
        if story != self.story() && !self.show_story(story, window, cx) {
            return;
        }
        self.select(Selection::from_range(change.range), window, cx);
    }
}
