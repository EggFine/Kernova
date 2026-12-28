//! The editor: a document with a selection, undo history, layout and the
//! commands that change them. Each kind of command has a file of its own in
//! this folder.

use crate::actions::*;
use crate::element::DocumentElement;
use crate::fonts::FontBook;
use crate::layout::{DocumentLayout, Look, Markup};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, Styled, Window, div, px,
};
use kernova_document::{
    Block, BlockId, Changes, Document, EditError, History, ImageId, Origin, Paragraph, Position,
    Range, RequestId, Revision, RunProps, StoryId, StyleId, Transaction, Tx,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod accessibility;
mod clipboard;
mod comments;
mod formatting;
mod hyperlinks;
mod input;
mod lists;
mod mouse;
mod moving;
mod navigation;
mod page_text;
mod paragraphs;
mod per_block;
pub(crate) mod pictures;
mod requests;
mod search;
mod sections;
mod styles;
mod tables;
mod text_view;
mod tracking;
mod view;
mod word_formatting;
mod word_keys;

use accessibility::SharedText;
use comments::Comments;
use hyperlinks::HoveredLink;
use input::Composition;
use mouse::Drag;
use page_text::PageTextEdit;
use per_block::{PerBlock, words};
pub use pictures::PictureOperation;
use search::Search;
use tables::ColumnBorder;
use tracking::Tracking;

pub use comments::{CardColumn, CommentAnchor, CommentPlaces, NoteAnchor, comment_text};
pub(crate) use comments::{CommentTint, text_beside};
pub use formatting::Formatting;
pub(crate) use mouse::thumb;
pub(crate) use page_text::EdgeMark;
pub use page_text::PageTextPlace;
pub use per_block::count_words;
pub use requests::EditBy;
pub use search::SearchStatus;
pub use sections::{PageScope, PageSettings};
pub use styles::{StyleLook, goes_round, new_style_id, style_to_look};
pub use tables::{TableCommand, TablePlace};
pub(crate) use text_view::TextView;
pub use tracking::Resolved;
pub(crate) use view::{Frame, MarkLook, ParagraphMarks};
pub use word_formatting::{
    CaseChange, CopiedFormat, MAX_FONT_SIZE, MIN_FONT_SIZE, change_case, next_case, next_font_size,
};

/// Space around and between pages, in pixels.
pub const PAGE_GAP: Pixels = px(24.);

/// Width of the scroll bars.
pub const SCROLLBAR_WIDTH: Pixels = px(10.);

/// The least and the most the pages zoom to: Word's 10% and 500%.
pub const MIN_ZOOM: f32 = 0.1;

pub const MAX_ZOOM: f32 = 5.0;

/// Typing within this long of the last keystroke is undone together.
const TYPING_GROUP: Duration = Duration::from_millis(1500);

/// The selected text: from `anchor`, where it started, to `head`, where the
/// cursor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub head: Position,
    /// The cursor sits at the end of a wrapped line rather than at the start
    /// of the next one.
    pub upstream: bool,
}

impl Selection {
    pub fn collapsed(at: Position) -> Self {
        Selection {
            anchor: at,
            head: at,
            upstream: false,
        }
    }

    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }

    pub fn range(&self) -> Range {
        Range::new(self.anchor, self.head)
    }

    fn from_range(range: Range) -> Self {
        Selection {
            anchor: range.start,
            head: range.end,
            upstream: false,
        }
    }
}

/// What the editor tells its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    /// The document changed.
    Edited,
    /// The selection moved.
    SelectionChanged,
    /// The page count or the cursor's page changed.
    PagesChanged,
    /// The text a comment is on was clicked.
    CommentClicked(StoryId),
    /// The pointer went onto the text of a tracked change, or off it.
    ChangeHovered,
    /// A picture edit could not be applied to the selected image.
    PictureError(&'static str),
    /// Something was to be changed while the text shows as it was
    /// [before the changes](Editor::shows_original), where nothing can be.
    EditRefused,
    /// Something was changed that is not a tracked change though changes are
    /// tracked: the document has none of that kind.
    LeftUntracked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    /// Character formatting from [`Editor::format_selection`]. Changes to the
    /// same selection in quick succession, such as while a color slider is
    /// dragged, are undone together.
    Formatting,
    Other,
    /// Something that the document has no tracked changes for.
    Untracked,
}

/// A paginated document editor.
pub struct Editor {
    focus_handle: FocusHandle,
    doc: Document,
    history: History,
    selection: Selection,
    goal_x: Option<Pixels>,
    pending: Option<RunProps>,
    composition: Option<Composition>,
    zoom: f32,
    dark_paper: bool,
    single_page: bool,
    scroll: Point<Pixels>,
    viewport: Bounds<Pixels>,
    autoscroll: bool,
    drag: Option<Drag>,
    cropping: bool,
    extra_pictures: Vec<Position>,
    picture_cursor: Option<gpui_kit::CursorStyle>,
    /// The column edge under the pointer, which a press would drag.
    column_hover: Option<ColumnBorder>,
    /// Whether the pointer is on selected text, which a press would drag.
    selected_hover: bool,
    /// Whether the pointer is on a line beside what changed.
    bar_hover: bool,
    /// The link under the pointer, whose address shows beside it.
    hovered_link: Option<HoveredLink>,
    /// The header or footer being edited on the page.
    page_text: Option<PageTextEdit>,
    last_typing: Option<(Position, Instant)>,
    /// The selection and time of the last [`Editor::format_selection`].
    last_formatting: Option<(Range, Instant)>,
    modified: bool,
    /// The state that is in the file; `None` if none that undo reaches is.
    saved: Option<Revision>,
    fonts: Option<FontBook>,
    /// The document as it was last laid out, and what changed since.
    layout: Option<Rc<DocumentLayout>>,
    not_laid_out: Changes,
    /// The text as screen readers get it, while there are any.
    accessible_text: SharedText,
    /// The page count and cursor page last reported.
    pages_reported: (usize, usize),
    /// The words of each block.
    words: PerBlock<usize>,
    /// The styles something is in, once they were asked for.
    styles_used: RefCell<Option<Rc<BTreeSet<StyleId>>>>,
    search: Option<Search>,
    /// How tracked changes show, and who has which colour.
    look: Look,
    tracking: Tracking,
    comments: Comments,
    /// The document's pictures as GPUI images, kept while their bytes stay
    /// the same so each is decoded once.
    images: Rc<HashMap<ImageId, Arc<gpui_kit::Image>>>,
    /// Whether paragraph marks, spaces, tabs and breaks show.
    show_marks: bool,
    /// The format painter in use, and what it and Ctrl+Alt+C copied.
    painter: Option<word_formatting::Painter>,
    copied_format: Option<CopiedFormat>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Editor {
    pub fn new(doc: Document, cx: &mut Context<Self>) -> Self {
        let start = doc.start();
        let history = History::default();
        let mut editor = Editor {
            focus_handle: cx.focus_handle(),
            words: PerBlock::new(&doc, words),
            doc,
            saved: Some(history.revision()),
            history,
            selection: Selection::collapsed(start),
            goal_x: None,
            pending: None,
            composition: None,
            zoom: 1.0,
            dark_paper: false,
            single_page: false,
            scroll: Point::default(),
            viewport: Bounds::default(),
            autoscroll: true,
            drag: None,
            cropping: false,
            extra_pictures: vec![],
            picture_cursor: None,
            column_hover: None,
            selected_hover: false,
            bar_hover: false,
            hovered_link: None,
            page_text: None,
            last_typing: None,
            last_formatting: None,
            modified: false,
            fonts: None,
            layout: None,
            not_laid_out: Changes::default(),
            accessible_text: SharedText::default(),
            pages_reported: (0, 0),
            styles_used: RefCell::default(),
            search: None,
            look: Look::default(),
            tracking: Tracking::default(),
            comments: Comments::default(),
            images: Rc::new(HashMap::new()),
            show_marks: false,
            painter: None,
            copied_format: None,
        };
        editor.find_tracked();
        editor.find_comments();
        editor
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Replaces the document, as when a file is opened, and forgets the
    /// undo history.
    pub fn set_document(&mut self, doc: Document, cx: &mut Context<Self>) {
        self.cropping = false;
        self.extra_pictures.clear();
        self.drag = None;
        self.picture_cursor = None;
        self.selection = Selection::collapsed(doc.start());
        self.doc = doc;
        self.page_text = None;
        self.history.clear();
        self.composition = None;
        self.pending = None;
        self.goal_x = None;
        self.scroll = Point::default();
        self.modified = false;
        self.saved = Some(self.history.revision());
        self.layout = None;
        self.not_laid_out = Changes::default();
        self.words = PerBlock::new(&self.doc, words);
        self.styles_used.take();
        self.look.authors.forget();
        // Everyone sees at first what others changed.
        self.look.markup = Markup::All;
        self.find_matches();
        self.find_comments();
        self.find_tracked();
        self.autoscroll = true;
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    /// Whether the document changed since it was opened or last saved.
    pub fn is_modified(&self) -> bool {
        self.modified
    }

    /// Marks the document as changed since it was saved, as when it was
    /// recovered after a crash.
    pub fn mark_modified(&mut self, cx: &mut Context<Self>) {
        self.modified = true;
        self.saved = None;
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    /// The state the document is in, to tell [`Editor::mark_saved`] what
    /// was saved.
    pub fn revision(&self) -> Revision {
        self.history.revision()
    }

    /// Marks the document as saved the way it was at `saved`. What was
    /// changed while the file was being written is not in it.
    pub fn mark_saved(&mut self, saved: Revision, cx: &mut Context<Self>) {
        self.saved = Some(saved);
        self.modified = self.history.revision() != saved;
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    /// Whether the user is in the middle of a word with an input method.
    /// The word goes in as it is if the focus has gone elsewhere since.
    pub fn is_composing(&self, window: &Window) -> bool {
        self.composition.is_some()
            && window.is_window_active()
            && self.focus_handle.is_focused(window)
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// How many words the document has; see [`crate::count_words`].
    pub fn word_count(&self) -> usize {
        self.words.iter().sum()
    }

    fn ordered_selection(&self) -> (Position, Position) {
        let Selection { anchor, head, .. } = self.selection;
        match self.doc.compare(anchor, head) {
            Some(std::cmp::Ordering::Greater) => (head, anchor),
            _ => (anchor, head),
        }
    }

    /// The nearest valid position to one that may no longer exist.
    fn clamp(&self, pos: Position) -> Position {
        match self.doc.paragraph(pos.block) {
            Some(paragraph) => {
                let mut offset = pos.offset.min(paragraph.len());
                while !paragraph.is_char_boundary(offset) {
                    offset -= 1;
                }
                Position::new(pos.block, offset)
            }
            None => self.doc.start(),
        }
    }

    /// The blocks of the text the cursor is in.
    fn text_blocks(&self) -> &[Block] {
        self.doc.story(self.story()).unwrap_or(self.doc.blocks())
    }

    /// The blocks from one to another, of whichever text they are in.
    fn blocks_between(&self, first: BlockId, last: BlockId) -> &[Block] {
        let place = |block| self.doc.place_in_story(block);
        let (Some((story, first)), Some((_, last))) = (place(first), place(last)) else {
            return &[];
        };
        let blocks = self.doc.story(story).unwrap_or_default();
        blocks.get(first..=last).unwrap_or_default()
    }

    fn select(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.cropping = false;
        self.extra_pictures.clear();
        self.picture_cursor = None;
        self.selection = selection;
        self.pending = None;
        self.last_typing = None;
        self.last_formatting = None;
        self.autoscroll = true;
        self.follow_cursor_to_comment();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    fn paragraph_text(&self, block: BlockId) -> String {
        self.doc
            .paragraph(block)
            .map(Paragraph::text)
            .unwrap_or_default()
    }

    /// Makes an edit of the text from the current selection, records it for
    /// undo and moves the selection to where the closure says.
    fn edit(
        &mut self,
        kind: EditKind,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>, Selection) -> Result<Selection, EditError>,
    ) -> bool {
        if self.shows_original() {
            cx.emit(EditorEvent::EditRefused);
            return false;
        }
        self.edit_any(kind, window, cx, f)
    }

    /// The same for something that is not the text itself, such as what
    /// comments say.
    fn edit_any(
        &mut self,
        kind: EditKind,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>, Selection) -> Result<Selection, EditError>,
    ) -> bool {
        self.commit_composition();
        let before = self.selection;
        let by = self.writer(cx);
        let result = (self.doc).edit_by(Origin::User, by, |tx| f(tx, before));
        let (after, mut transaction) = match result {
            Ok(done) => done,
            Err(error) => {
                log::warn!("edit failed: {error}");
                return false;
            }
        };
        if !transaction.is_empty() {
            let changes = transaction.changes(&self.doc);
            self.follow_comment_draft(&transaction);
            transaction.selection_before = Some(before.range());
            transaction.selection_after = Some(after.range());
            let continues_typing = kind == EditKind::Typing
                && before.is_collapsed()
                && self
                    .last_typing
                    .is_some_and(|(end, time)| end == before.head && time.elapsed() < TYPING_GROUP);
            let continues_formatting = kind == EditKind::Formatting
                && self.last_formatting.is_some_and(|(range, time)| {
                    range == before.range() && time.elapsed() < TYPING_GROUP
                });
            let starts_page_text = self.keep_added_page_text();
            if continues_typing || continues_formatting || starts_page_text {
                self.history.record_merged(transaction);
            } else {
                self.history.record(transaction);
            }
            self.changed(changes, window, cx);
            if kind == EditKind::Untracked && self.tracks_changes() {
                cx.emit(EditorEvent::LeftUntracked);
            }
        }
        self.cropping = false;
        if before != after {
            self.extra_pictures.clear();
        }
        self.selection = after;
        self.last_typing = (kind == EditKind::Typing).then(|| (after.head, Instant::now()));
        self.last_formatting =
            (kind == EditKind::Formatting).then(|| (after.range(), Instant::now()));
        self.goal_x = None;
        self.autoscroll = true;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
        true
    }

    /// Makes an edit on behalf of `origin`, such as an MCP client, and
    /// records it for undo, leaving the person's selection on the same text.
    ///
    /// Unlike typing, the edit does not scroll the view or merge with other
    /// edits in the undo history. Text being composed with an input method
    /// is committed first. If `f` fails, nothing changes.
    pub fn edit_document<T>(
        &mut self,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        self.make_edit(origin, None, None, window, cx, f)
    }

    /// Makes an edit for [`Editor::edit_document`], or for a request to the
    /// assistant. It is a tracked change of `by`'s, if the document tracks
    /// them. `None` is for what is never one.
    fn make_edit<T>(
        &mut self,
        origin: Origin,
        request: Option<RequestId>,
        by: Option<EditBy>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        self.commit_composition();
        let before = self.selection;
        let (value, mut transaction) = match by {
            None => self.doc.edit(origin, f)?,
            Some(EditBy { stamp, always }) if always => self.doc.edit_tracked(origin, stamp, f)?,
            Some(EditBy { stamp, .. }) => self.doc.edit_by(origin, stamp, f)?,
        };
        if transaction.is_empty() {
            return Ok(value);
        }
        let after = Selection {
            anchor: transaction.map_position(&self.doc, before.anchor),
            head: transaction.map_position(&self.doc, before.head),
            upstream: false,
        };
        transaction.selection_before = Some(before.range());
        transaction.selection_after = Some(after.range());
        let changes = transaction.changes(&self.doc);
        self.follow_comment_draft(&transaction);
        self.keep_added_page_text();
        if let Some(edit) = &mut self.page_text {
            let body = &mut edit.body;
            body.anchor = transaction.map_position(&self.doc, body.anchor);
            body.head = transaction.map_position(&self.doc, body.head);
        }
        match request {
            Some(request) => self.history.record_for(request, transaction),
            None => self.history.record(transaction),
        }
        self.changed(changes, window, cx);
        self.last_typing = None;
        self.last_formatting = None;
        if after != before {
            self.selection = after;
            self.goal_x = None;
            window.notify_text_selection_changed(&self.focus_handle);
            cx.emit(EditorEvent::SelectionChanged);
        }
        cx.notify();
        Ok(value)
    }

    /// Makes what is kept about the document follow a change of it: the
    /// layout, when it is next shown, the word count and the search matches.
    fn follow(&mut self, changes: Changes) {
        if !changes.blocks.is_empty() {
            self.words.update(&self.doc, &changes, words);
            self.styles_used.take();
            self.follow_matches(&changes);
        }
        self.follow_comments(&changes);
        self.follow_tracked(&changes);
        self.not_laid_out.append(changes);
    }

    fn changed(&mut self, changes: Changes, window: &mut Window, cx: &mut Context<Self>) {
        self.modified = true;
        self.follow(changes);
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(EditorEvent::Edited);
    }

    /// Follows a step the history took, which may lead back to what is in
    /// the file.
    fn stepped(&mut self, applied: &Transaction, window: &mut Window, cx: &mut Context<Self>) {
        self.modified = Some(self.history.revision()) != self.saved;
        self.follow(applied.changes(&self.doc));
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(EditorEvent::Edited);
    }

    /// Follows a transaction that undo or redo applied, and selects what it
    /// says.
    fn follow_history(
        &mut self,
        applied: &Transaction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = applied.selection_after.map_or_else(
            || Selection::collapsed(self.doc.start()),
            Selection::from_range,
        );
        let selection = Selection {
            anchor: self.clamp(selection.anchor),
            head: self.clamp(selection.head),
            upstream: false,
        };
        self.follow_comment_draft(applied);
        self.stepped(applied, window, cx);
        self.select(selection, window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.drop_added_page_text();
        self.last_typing = None;
        self.last_formatting = None;
        match self.history.undo(&mut self.doc) {
            Ok(Some(applied)) => self.follow_history(&applied, window, cx),
            Ok(None) => {}
            Err(error) => log::warn!("undo failed: {error}"),
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.drop_added_page_text();
        self.last_typing = None;
        self.last_formatting = None;
        match self.history.redo(&mut self.doc) {
            Ok(Some(applied)) => self.follow_history(&applied, window, cx),
            Ok(None) => {}
            Err(error) => log::warn!("redo failed: {error}"),
        }
    }

    /// The document as PDF, laid out as the editor shows it at 100%.
    pub fn export_pdf(
        &mut self,
        options: crate::pdf::PdfOptions,
        window: &mut Window,
    ) -> Result<crate::pdf::PdfFile, crate::pdf::PdfError> {
        let fonts = self.font_book(window);
        crate::pdf::export_pdf(&self.doc, options, &fonts, window.text_system())
    }

    fn font_book(&mut self, window: &Window) -> FontBook {
        self.fonts
            .get_or_insert_with(|| FontBook::new(window.text_system().all_font_names()))
            .clone()
    }

    pub fn undo_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo(&Undo, window, cx);
    }

    pub fn redo_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.redo(&Redo, window, cx);
    }

    /// Who made the change that undo would revert next.
    pub fn undo_origin(&self) -> Option<Origin> {
        if self.composition.is_some() {
            // Undo commits the composed text first, then undoes it.
            return Some(Origin::User);
        }
        self.history.undo_origin()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo() || self.composition.is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let context = match self.is_editing_page_text() {
            true => format!("{CONTEXT} {PAGE_TEXT_CONTEXT}"),
            false => CONTEXT.to_owned(),
        };
        let editor = self
            .accessible(div().id("kernova-editor"), cx)
            .key_context(context.as_str())
            .track_focus(&self.focus_handle)
            .size_full()
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::move_word_left))
            .on_action(cx.listener(Self::move_word_right))
            .on_action(cx.listener(Self::move_line_start))
            .on_action(cx.listener(Self::move_line_end))
            .on_action(cx.listener(Self::move_document_start))
            .on_action(cx.listener(Self::move_document_end))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::select_document_start))
            .on_action(cx.listener(Self::select_document_end))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::line_break))
            .on_action(cx.listener(Self::insert_page_break))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(Self::toggle_italic))
            .on_action(cx.listener(Self::toggle_underline))
            .on_action(cx.listener(Self::toggle_strikethrough))
            .on_action(cx.listener(Self::style_normal))
            .on_action(cx.listener(Self::style_heading1))
            .on_action(cx.listener(Self::style_heading2))
            .on_action(cx.listener(Self::style_heading3))
            .on_action(cx.listener(Self::toggle_bullet_list))
            .on_action(cx.listener(Self::toggle_numbered_list))
            .on_action(cx.listener(Self::align_left))
            .on_action(cx.listener(Self::align_center))
            .on_action(cx.listener(Self::increase_indent))
            .on_action(cx.listener(Self::decrease_indent))
            .on_action(cx.listener(Self::align_right))
            .on_action(cx.listener(Self::align_justify))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::zoom_reset))
            .on_action(cx.listener(Self::toggle_superscript))
            .on_action(cx.listener(Self::toggle_subscript))
            .on_action(cx.listener(Self::reset_character_formatting))
            .on_action(cx.listener(Self::reset_paragraph_formatting))
            .on_action(cx.listener(Self::grow_font))
            .on_action(cx.listener(Self::shrink_font))
            .on_action(cx.listener(Self::grow_font_one_point))
            .on_action(cx.listener(Self::shrink_font_one_point))
            .on_action(cx.listener(Self::cycle_case))
            .on_action(cx.listener(Self::copy_format))
            .on_action(cx.listener(Self::paste_format))
            .on_action(cx.listener(Self::cancel_format_painter))
            .on_action(cx.listener(Self::move_paragraphs_up))
            .on_action(cx.listener(Self::move_paragraphs_down))
            .on_action(cx.listener(Self::end_page_text_action))
            .on_action(cx.listener(Self::paste_text_only))
            .on_action(cx.listener(Self::toggle_formatting_marks))
            .on_action(cx.listener(Self::space_single))
            .on_action(cx.listener(Self::space_double))
            .on_action(cx.listener(Self::space_one_and_half))
            .on_action(cx.listener(Self::hanging_indent))
            .on_action(cx.listener(Self::unhang_indent))
            .child(DocumentElement::new(cx.entity()));
        let link_tip = self.link_tip(cx);
        let layout_button = self.quick_layout(window, cx);
        div()
            .relative()
            .size_full()
            .child(editor)
            .when_some(layout_button, |this, button| this.child(button))
            .when_some(link_tip, |this, tip| this.child(tip))
    }
}
