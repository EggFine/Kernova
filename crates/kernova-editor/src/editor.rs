//! The editor: a document with a selection, undo history, layout and the
//! commands that change them. Each kind of command has a file of its own in
//! this folder.

use crate::actions::*;
use crate::element::DocumentElement;
use crate::fonts::FontBook;
use crate::layout::{DocumentLayout, LayoutCache};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, Styled, Window, div, px,
};
use kernova_document::{
    BlockId, Document, EditError, History, ImageId, Origin, PageSetup, Paragraph, Position, Range,
    RequestId, RunProps, Tx,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod clipboard;
mod formatting;
mod hyperlinks;
mod input;
mod lists;
mod mouse;
mod navigation;
mod page_text;
mod paragraphs;
mod pictures;
mod requests;
mod search;
mod tables;
mod view;
mod word_formatting;
mod word_keys;

use hyperlinks::HoveredLink;
use input::Composition;
use mouse::Drag;
use page_text::PageTextEdit;
use search::Search;
use tables::ColumnBorder;
use view::DocumentMarks;

pub use formatting::Formatting;
pub(crate) use mouse::thumb;
pub use page_text::PageTextKind;
pub use search::SearchStatus;
pub use tables::{TableCommand, TablePlace};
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    /// Character formatting from [`Editor::format_selection`]. Changes to the
    /// same selection in quick succession, such as while a color slider is
    /// dragged, are undone together.
    Formatting,
    /// A change to the header or footer being edited on the page. Those of
    /// one editing are undone together, and leave the view where it is.
    PageText,
    Other,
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
    scroll: Point<Pixels>,
    viewport: Bounds<Pixels>,
    autoscroll: bool,
    drag: Option<Drag>,
    /// The column edge under the pointer, which a press would drag.
    column_hover: Option<ColumnBorder>,
    /// The link under the pointer, whose address shows beside it.
    hovered_link: Option<HoveredLink>,
    /// The header or footer being edited on the page.
    page_text: Option<PageTextEdit>,
    /// Whether the header or footer being edited has been changed yet, so
    /// that later changes join the same step to undo.
    page_text_changed: bool,
    last_typing: Option<(Position, Instant)>,
    /// The selection and time of the last [`Editor::format_selection`].
    last_formatting: Option<(Range, Instant)>,
    modified: bool,
    revision: u64,
    fonts: Option<FontBook>,
    cache: LayoutCache,
    layout: Option<Rc<DocumentLayout>>,
    layout_key: Option<(u64, u32)>,
    /// The page count and cursor page last reported.
    pages_reported: (usize, usize),
    word_count: std::cell::Cell<Option<(u64, usize)>>,
    search: Option<Search>,
    /// The document's pictures as GPUI images, kept while their bytes stay
    /// the same so each is decoded once.
    images: Rc<HashMap<ImageId, Arc<gpui_kit::Image>>>,
    /// Whether paragraph marks, spaces, tabs and breaks show.
    show_marks: bool,
    /// The paragraphs' formatting marks, and the revision and zoom they are
    /// of.
    marks_text: Option<(u64, f32, DocumentMarks)>,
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
        Editor {
            focus_handle: cx.focus_handle(),
            doc,
            history: History::default(),
            selection: Selection::collapsed(start),
            goal_x: None,
            pending: None,
            composition: None,
            zoom: 1.0,
            scroll: Point::default(),
            viewport: Bounds::default(),
            autoscroll: true,
            drag: None,
            column_hover: None,
            hovered_link: None,
            page_text: None,
            page_text_changed: false,
            last_typing: None,
            last_formatting: None,
            modified: false,
            revision: 0,
            fonts: None,
            cache: LayoutCache::default(),
            layout: None,
            layout_key: None,
            pages_reported: (0, 0),
            word_count: std::cell::Cell::new(None),
            search: None,
            images: Rc::new(HashMap::new()),
            show_marks: false,
            marks_text: None,
            painter: None,
            copied_format: None,
        }
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Replaces the document, as when a file is opened, and forgets the
    /// undo history.
    pub fn set_document(&mut self, doc: Document, cx: &mut Context<Self>) {
        self.selection = Selection::collapsed(doc.start());
        self.doc = doc;
        self.history.clear();
        self.composition = None;
        self.pending = None;
        self.goal_x = None;
        self.scroll = Point::default();
        self.modified = false;
        self.bump_revision();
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
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    pub fn mark_saved(&mut self, cx: &mut Context<Self>) {
        self.modified = false;
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Words as Word counts them for Chinese: each Chinese, Japanese or
    /// Korean character, plus each run of other letters and digits.
    pub fn word_count(&self) -> usize {
        if let Some((revision, count)) = self.word_count.get()
            && revision == self.revision
        {
            return count;
        }
        let count = self.count_words();
        self.word_count.set(Some((self.revision, count)));
        count
    }

    fn count_words(&self) -> usize {
        let mut count = 0;
        for (_, paragraph) in self.doc.paragraphs() {
            let mut in_word = false;
            for run in &paragraph.runs {
                for ch in run.text.chars() {
                    if crate::breaking::is_east_asian(ch) && ch.is_alphanumeric() {
                        count += 1;
                        in_word = false;
                    } else if ch.is_alphanumeric() {
                        if !in_word {
                            count += 1;
                        }
                        in_word = true;
                    } else {
                        in_word = false;
                    }
                }
            }
        }
        count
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

    fn select(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = selection;
        self.pending = None;
        self.last_typing = None;
        self.last_formatting = None;
        self.autoscroll = true;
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

    /// Makes an edit from the current selection, records it for undo and
    /// moves the selection to where the closure says.
    fn edit(
        &mut self,
        kind: EditKind,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>, Selection) -> Result<Selection, EditError>,
    ) -> bool {
        self.commit_composition();
        let before = self.selection;
        let result = self.doc.edit(Origin::User, |tx| f(tx, before));
        let (after, mut transaction) = match result {
            Ok(done) => done,
            Err(error) => {
                log::warn!("edit failed: {error}");
                return false;
            }
        };
        if !transaction.is_empty() {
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
            let continues_page_text = kind == EditKind::PageText && self.page_text_changed;
            if continues_typing || continues_formatting || continues_page_text {
                self.history.record_merged(transaction);
            } else {
                self.history.record(transaction);
            }
            self.changed(window, cx);
        }
        self.selection = after;
        self.last_typing = (kind == EditKind::Typing).then(|| (after.head, Instant::now()));
        self.last_formatting =
            (kind == EditKind::Formatting).then(|| (after.range(), Instant::now()));
        self.goal_x = None;
        self.autoscroll = kind != EditKind::PageText;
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
        self.make_edit(origin, None, window, cx, f)
    }

    /// Makes an edit for [`Editor::edit_document`], or for a request to the
    /// assistant.
    fn make_edit<T>(
        &mut self,
        origin: Origin,
        request: Option<RequestId>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        self.commit_composition();
        let before = self.selection;
        let (value, mut transaction) = self.doc.edit(origin, f)?;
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
        match request {
            Some(request) => self.history.record_for(request, transaction),
            None => self.history.record(transaction),
        }
        self.changed(window, cx);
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

    /// Notes that the document changed, so layout and search matches follow.
    fn bump_revision(&mut self) {
        self.revision += 1;
        if let Some(search) = &mut self.search {
            search.matches = Rc::new(self.doc.find(&search.query, search.case_sensitive));
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modified = true;
        self.bump_revision();
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(EditorEvent::Edited);
    }

    fn restore_selection(
        &mut self,
        range: Option<Range>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = range.map_or_else(
            || Selection::collapsed(self.doc.start()),
            Selection::from_range,
        );
        let selection = Selection {
            anchor: self.clamp(selection.anchor),
            head: self.clamp(selection.head),
            upstream: false,
        };
        self.changed(window, cx);
        self.select(selection, window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.last_typing = None;
        self.last_formatting = None;
        match self.history.undo(&mut self.doc) {
            Ok(Some(inverse)) => self.restore_selection(inverse.selection_after, window, cx),
            Ok(None) => {}
            Err(error) => log::warn!("undo failed: {error}"),
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.last_typing = None;
        self.last_formatting = None;
        match self.history.redo(&mut self.doc) {
            Ok(Some(transaction)) => {
                self.restore_selection(transaction.selection_after, window, cx)
            }
            Ok(None) => {}
            Err(error) => log::warn!("redo failed: {error}"),
        }
    }

    /// The document as PDF, laid out as the editor shows it at 100%.
    pub fn export_pdf(
        &mut self,
        window: &mut Window,
    ) -> Result<crate::pdf::PdfFile, crate::pdf::PdfError> {
        let fonts = self
            .fonts
            .get_or_insert_with(|| FontBook::new(window.text_system().all_font_names()))
            .clone();
        crate::pdf::export_pdf(&self.doc, &fonts, window.text_system())
    }

    /// Changes the paper and margins of the document, as one step to undo.
    pub fn set_page_setup(&mut self, page: PageSetup, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            tx.set_page(page)?;
            Ok(selection)
        });
    }

    /// Changes the paper, margins, header and footer, as one step to undo.
    pub fn set_page_layout(
        &mut self,
        page: PageSetup,
        header_footer: kernova_document::HeaderFooter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            tx.set_page(page)?;
            tx.set_header_footer(header_footer)?;
            Ok(selection)
        });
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The header or footer input sits outside the editor's key context,
        // so typing in it does not reach the body's commands.
        let overlay = self.page_text_overlay(cx);
        let editor = div()
            .id("kernova-editor")
            .key_context(CONTEXT)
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
            .on_action(cx.listener(Self::paste_text_only))
            .on_action(cx.listener(Self::toggle_formatting_marks))
            .on_action(cx.listener(Self::space_single))
            .on_action(cx.listener(Self::space_double))
            .on_action(cx.listener(Self::space_one_and_half))
            .on_action(cx.listener(Self::hanging_indent))
            .on_action(cx.listener(Self::unhang_indent))
            .child(DocumentElement::new(cx.entity()));
        let link_tip = self.link_tip(cx);
        div()
            .relative()
            .size_full()
            .child(editor)
            .when_some(overlay, |this, overlay| this.child(overlay))
            .when_some(link_tip, |this, tip| this.child(tip))
    }
}
