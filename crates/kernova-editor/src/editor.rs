//! The editor: a document with a selection, undo history, layout and the
//! commands that change them.

use crate::actions::*;
use crate::element::{self, DocumentElement};
use crate::fonts::FontBook;
use crate::layout::{self, DocumentLayout, LayoutCache, Scale};
use crate::links::{self, LinkDraft};
use gpui_kit::Hsla;
use gpui_kit::base::input::InputEditorStyle;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollEvent, Styled, Subscription,
    TextAlign, UTF16Selection, Window, div, point, px,
};
use gpui_kit::{AppContext as _, prelude::FluentBuilder as _};
use kernova_document::{
    Alignment, BlockId, CellRef, Color, Document, EditError, History, IMAGE_CHAR, ImageData,
    ImageFormat, ImageId, InlineImage, LineSpacing, ListKind, ListRef, MAX_LIST_LEVEL, Origin,
    PageSetup, Paragraph, ParagraphProps, Position, Range, Run, RunProps, StyleId, TableDef,
    TableId, Transaction, Tx,
};
use kernova_document::{FieldNames, HeaderFooter, PageText};
use neo_ui::{Button, Checkbox};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

mod word_formatting;
mod word_keys;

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

/// The formatting at the cursor, for showing in a toolbar.
#[derive(Clone, Debug, PartialEq)]
pub struct Formatting {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub style: StyleId,
    pub list: Option<ListKind>,
    pub alignment: Alignment,
    /// The font requested for Latin text, `None` for the default.
    pub font_family: Option<String>,
    /// The font requested for Chinese, Japanese and Korean text.
    pub font_family_east_asia: Option<String>,
    /// Whether the text at the cursor is Chinese, Japanese or Korean, so it
    /// shows in [`Formatting::font_family_east_asia`].
    pub east_asian: bool,
    /// Font size in points.
    pub font_size: f32,
    pub color: Option<Color>,
    pub highlight: Option<Color>,
    /// The line spacing of the paragraph at the cursor.
    pub line_spacing: LineSpacing,
    /// The table the cursor is in.
    pub table: Option<TablePlace>,
}

/// The cell the cursor is in, and its table's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TablePlace {
    pub table: TableId,
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    /// Whether the cursor's row is a heading row.
    pub header: bool,
    pub borders: bool,
    /// Whether the selection reaches over more than one cell of the table,
    /// which can then be merged.
    pub spans_cells: bool,
    /// Whether the cursor is in a merged cell, which can be split.
    pub merged: bool,
}

/// A change to the table the selection is in, for its rows and columns: the
/// ones the selection spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCommand {
    InsertRowAbove,
    InsertRowBelow,
    InsertColumnLeft,
    InsertColumnRight,
    DeleteRows,
    DeleteColumns,
    DeleteTable,
    /// Makes the rows heading rows, or ordinary ones if they all are.
    ToggleHeaderRows,
    ToggleBorders,
    /// Merges the cells the selection reaches over into one.
    MergeCells,
    /// Splits the merged cell at the cursor back into its cells.
    SplitCell,
}

/// Where the selection is among the matches of the search a find bar set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchStatus {
    /// How many matches the document has.
    pub count: usize,
    /// Which match, from 0, the selection is, if it is one.
    pub current: Option<usize>,
}

/// The text a find bar looks for and where it occurs.
struct Search {
    query: String,
    case_sensitive: bool,
    matches: Rc<Vec<Range>>,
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

/// A page's header or its footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTextKind {
    Header,
    Footer,
}

/// A header or footer being edited on its page.
struct PageTextEdit {
    kind: PageTextKind,
    /// The page, from 0, on which it is edited.
    page: usize,
    input: Entity<InputState>,
    alignment: Alignment,
    _subscription: Subscription,
}

/// Text being composed with an input method: inserted into the document so
/// it shows in place, but kept out of the undo history until it is committed.
struct Composition {
    block: BlockId,
    range: std::ops::Range<usize>,
    transaction: Transaction,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Text,
    VerticalScrollbar {
        grab: Pixels,
    },
    HorizontalScrollbar {
        grab: Pixels,
    },
    /// A table column's right edge, now at `x` from its page's left edge.
    Column {
        border: ColumnBorder,
        x: Pixels,
    },
}

/// The right edge of a table column, which can be dragged to make the
/// column wider or narrower.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ColumnBorder {
    table: TableId,
    /// The column, by index, whose right edge it is.
    column: usize,
    page: usize,
    /// The edge's place from its page's left edge, and the top and bottom of
    /// the table on the page, in pixels.
    x: Pixels,
    top: Pixels,
    bottom: Pixels,
}

/// The narrowest a column can be dragged, in points: half a centimetre.
const MIN_COLUMN_PT: f32 = 72.0 / 2.54 * 0.5;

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

#[derive(Serialize, Deserialize)]
struct ClipboardFragment {
    kernova: Vec<Paragraph>,
    /// The pictures the fragment's images show, so they paste into another
    /// document too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<ClipboardImage>,
}

#[derive(Serialize, Deserialize)]
struct ClipboardImage {
    id: ImageId,
    format: ImageFormat,
    /// The picture's bytes in base64.
    data: String,
}

/// Everything the element needs to paint a frame.
pub(crate) struct Frame {
    pub layout: Rc<DocumentLayout>,
    pub scroll: Point<Pixels>,
    pub page_left: Pixels,
    pub selection: Selection,
    pub composition: Option<(Position, Position)>,
    pub content_size: gpui_kit::Size<Pixels>,
    /// The search matches to highlight, and which one is selected.
    pub matches: Option<(Rc<Vec<Range>>, Option<usize>)>,
    /// The ascent and descent of the text typed next, when the person chose
    /// its formatting before typing; the caret takes its height.
    pub caret_metrics: Option<(Pixels, Pixels)>,
    /// The pictures images show, ready for GPUI to decode and draw.
    pub images: Rc<HashMap<ImageId, Arc<gpui_kit::Image>>>,
    /// The header or footer being edited, and the page it is edited on,
    /// which shows it in an input instead of drawing it.
    pub page_text_edit: Option<(PageTextKind, usize)>,
    /// The height of a header or footer line, in pixels.
    pub page_text_height: Pixels,
    /// The header and footer of each page in view.
    pub page_texts: Vec<(usize, Vec<layout::PageTextLine>)>,
    /// Whether the pointer is on a table column's edge, to show a resize
    /// cursor.
    pub column_cursor: bool,
    /// Whether the pointer is on a link with Ctrl held, which a click opens.
    pub link_cursor: bool,
    /// Where a dragged column edge is: its page, its x from the page's left
    /// edge, and the table's top and bottom on the page.
    pub column_guide: Option<(usize, Pixels, Pixels, Pixels)>,
    /// The paragraphs' formatting marks, while they show.
    pub marks: Option<DocumentMarks>,
}

/// How to draw one formatting mark: at the size and in the colour of the
/// character it stands for, as Word draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkLook {
    pub size: Pixels,
    pub color: Hsla,
}

/// A paragraph's formatting marks, while they show.
#[derive(Clone, Debug)]
pub struct ParagraphMarks {
    pub text: String,
    /// The look of each space, tab and break, by byte offset.
    pub chars: HashMap<usize, MarkLook>,
    /// The paragraph mark's: the formatting the paragraph ends with, which
    /// for a paragraph of only a picture is the text's, not the picture's
    /// height.
    pub end: MarkLook,
}

/// Every paragraph's formatting marks, by its block.
pub type DocumentMarks = Rc<HashMap<BlockId, ParagraphMarks>>;

/// The characters that have a formatting mark.
fn has_mark(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{3000}' | '\t' | kernova_document::LINE_BREAK | kernova_document::PAGE_BREAK
    )
}

/// What a paragraph's formatting marks look like at a zoom.
pub(crate) fn paragraph_marks(
    doc: &Document,
    paragraph: &Paragraph,
    scale: Scale,
) -> ParagraphMarks {
    let look = |props: &RunProps| MarkLook {
        size: scale.pt(props.font_size.unwrap_or(layout::DEFAULT_FONT_SIZE_PT)),
        color: element::mark_color(props.color),
    };
    let mut chars = HashMap::new();
    let mut start = 0;
    for run in &paragraph.runs {
        let props = doc.effective_run_props(paragraph, &run.props);
        for (index, c) in run.text.char_indices() {
            if has_mark(c) {
                chars.insert(start + index, look(&props));
            }
        }
        start += run.text.len();
    }
    let text = paragraph.text();
    let end = look(&doc.effective_run_props(paragraph, &paragraph.props_at(text.len())));
    ParagraphMarks { text, chars, end }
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

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = (zoom * 20.0).round() / 20.0;
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if zoom != self.zoom {
            let ratio = zoom / self.zoom;
            self.scroll = point(self.scroll.x * ratio, self.scroll.y * ratio);
            self.zoom = zoom;
            self.autoscroll = true;
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
        }
    }

    pub fn page_count(&self) -> usize {
        self.layout.as_ref().map_or(1, |layout| layout.page_count)
    }

    /// The page the cursor is on, counted from 1.
    pub fn current_page(&self) -> usize {
        self.layout
            .as_ref()
            .and_then(|layout| layout.page_of(self.selection.head))
            .map_or(1, |page| page + 1)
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

    /// The formatting at the cursor or at the start of the selection.
    pub fn formatting(&self) -> Formatting {
        let (start, _) = self.ordered_selection();
        let paragraph = self.doc.paragraph(start.block).cloned().unwrap_or_default();
        let text = paragraph.text();
        // The character whose formatting shows: the one typed text would
        // continue at a cursor, the first selected one otherwise.
        let offset = if self.selection.is_collapsed() {
            start.offset
        } else {
            next_grapheme(&text, start.offset)
        };
        let props = self
            .pending
            .clone()
            .unwrap_or_else(|| paragraph.props_at(offset));
        let shown = text[..offset]
            .chars()
            .next_back()
            .or_else(|| text[offset..].chars().next());
        let run = self.doc.effective_run_props(&paragraph, &props);
        Formatting {
            bold: run.bold == Some(true),
            italic: run.italic == Some(true),
            underline: run.underline == Some(true),
            strikethrough: run.strikethrough == Some(true),
            superscript: run.vertical_align == Some(kernova_document::VerticalAlign::Superscript),
            subscript: run.vertical_align == Some(kernova_document::VerticalAlign::Subscript),
            style: paragraph.style.clone(),
            list: paragraph
                .list
                .and_then(|list| self.doc.list(list.list))
                .map(|list| list.kind),
            alignment: self
                .doc
                .effective_paragraph_props(&paragraph)
                .alignment
                .unwrap_or_default(),
            font_family: run.font_family.clone(),
            font_family_east_asia: run.font_family_east_asia.clone(),
            east_asian: shown.is_none_or(crate::breaking::is_east_asian),
            font_size: run.font_size.unwrap_or(layout::DEFAULT_FONT_SIZE_PT),
            color: run.color,
            highlight: run.highlight,
            line_spacing: self
                .doc
                .effective_paragraph_props(&paragraph)
                .line_spacing
                .unwrap_or(LineSpacing::Multiple(1.0)),
            table: paragraph.cell.and_then(|cell| {
                let table = self.doc.table(cell.table)?;
                let (row, column) = table.cell_index(cell)?;
                let (_, end) = self.ordered_selection();
                let end_cell = self.doc.paragraph(end.block).and_then(|p| p.cell);
                let (rows, columns) = table.area_at(row, column);
                Some(TablePlace {
                    table: cell.table,
                    row,
                    column,
                    rows: table.rows.len(),
                    columns: table.columns.len(),
                    header: table.rows[row].header,
                    borders: table.borders,
                    spans_cells: end_cell.is_some_and(|end| end.table == cell.table && end != cell),
                    merged: rows.len() * columns.len() > 1,
                })
            }),
        }
    }

    // ----- Selection helpers -------------------------------------------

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

    /// Moves the cursor, extending the selection or collapsing it.
    fn move_head(
        &mut self,
        head: Position,
        upstream: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anchor = if extend { self.selection.anchor } else { head };
        self.goal_x = None;
        self.select(
            Selection {
                anchor,
                head,
                upstream,
            },
            window,
            cx,
        );
    }

    fn paragraph_text(&self, block: BlockId) -> String {
        self.doc
            .paragraph(block)
            .map(Paragraph::text)
            .unwrap_or_default()
    }

    fn neighbour_block(&self, block: BlockId, forward: bool) -> Option<BlockId> {
        let index = self.doc.index_of(block)?;
        let next = if forward {
            index.checked_add(1)?
        } else {
            index.checked_sub(1)?
        };
        self.doc.blocks().get(next).map(|block| block.id)
    }

    fn step(&self, pos: Position, forward: bool, by_word: bool) -> Position {
        let text = self.paragraph_text(pos.block);
        if forward {
            if pos.offset < text.len() {
                let offset = if by_word {
                    next_word(&text, pos.offset)
                } else {
                    next_grapheme(&text, pos.offset)
                };
                Position::new(pos.block, offset)
            } else if let Some(next) = self.neighbour_block(pos.block, true) {
                Position::new(next, 0)
            } else {
                pos
            }
        } else if pos.offset > 0 {
            let offset = if by_word {
                previous_word(&text, pos.offset)
            } else {
                previous_grapheme(&text, pos.offset)
            };
            Position::new(pos.block, offset)
        } else if let Some(previous) = self.neighbour_block(pos.block, false) {
            Position::new(previous, self.paragraph_text(previous).len())
        } else {
            pos
        }
    }

    fn horizontal(
        &mut self,
        forward: bool,
        by_word: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        if !extend && !self.selection.is_collapsed() && !by_word {
            let (start, end) = self.ordered_selection();
            let to = if forward { end } else { start };
            self.move_head(to, false, false, window, cx);
            return;
        }
        let head = self.step(self.selection.head, forward, by_word);
        self.move_head(head, false, extend, window, cx);
    }

    fn vertical(
        &mut self,
        lines: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let selection = self.selection;
        let (Some(caret), Some(current)) = (
            layout.caret(selection.head, selection.upstream),
            layout.placed_line(selection.head, selection.upstream),
        ) else {
            return;
        };
        let goal = self.goal_x.unwrap_or(caret.x);
        let mut target = Some(current);
        for _ in 0..lines.unsigned_abs() {
            target = target.and_then(|line| layout.vertical(line, lines > 0, goal));
        }
        let (head, upstream) = match target {
            Some(target) => layout.hit_line(target, goal),
            None if lines < 0 => (self.doc.start(), false),
            None => (self.doc.end(), false),
        };
        self.move_head(head, upstream, extend, window, cx);
        self.goal_x = Some(goal);
    }

    fn line_edge(&mut self, end: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let Some(placed) = layout.placed_line(self.selection.head, self.selection.upstream) else {
            return;
        };
        let (start_pos, end_pos) = layout.line_ends(placed);
        let (head, upstream) = if end { end_pos } else { start_pos };
        self.move_head(head, upstream, extend, window, cx);
    }

    fn document_edge(
        &mut self,
        end: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let head = if end {
            self.doc.end()
        } else {
            self.doc.start()
        };
        self.move_head(head, false, extend, window, cx);
    }

    fn page(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let Some(caret) = layout.caret(self.selection.head, self.selection.upstream) else {
            return;
        };
        let distance = self.viewport.size.height.max(px(100.));
        let distance = if down { distance } else { -distance };
        let page_top = self.page_top(&layout, caret.page);
        let target_y = page_top + caret.top + caret.height / 2. + distance;
        let goal = self.goal_x.unwrap_or(caret.x);
        let (head, upstream) = self
            .content_hit(&layout, point(self.page_left(&layout) + goal, target_y))
            .unwrap_or((
                if down {
                    self.doc.end()
                } else {
                    self.doc.start()
                },
                false,
            ));
        self.scroll.y += distance;
        self.move_head(head, upstream, extend, window, cx);
        self.goal_x = Some(goal);
    }

    // ----- Geometry ------------------------------------------------------

    /// Top of a page in content coordinates (before scrolling).
    fn page_top(&self, layout: &DocumentLayout, page: usize) -> Pixels {
        PAGE_GAP + (layout.geometry.height + PAGE_GAP) * page as f32
    }

    /// Left of the pages in content coordinates.
    fn page_left(&self, layout: &DocumentLayout) -> Pixels {
        let free = self.viewport.size.width - layout.geometry.width;
        if free > PAGE_GAP * 2. {
            free / 2.
        } else {
            PAGE_GAP
        }
    }

    fn content_size(&self, layout: &DocumentLayout) -> gpui_kit::Size<Pixels> {
        gpui_kit::size(
            layout.geometry.width + PAGE_GAP * 2.,
            PAGE_GAP + (layout.geometry.height + PAGE_GAP) * layout.page_count as f32,
        )
    }

    /// The position under a point in content coordinates.
    fn content_hit(&self, layout: &DocumentLayout, at: Point<Pixels>) -> Option<(Position, bool)> {
        let stride = layout.geometry.height + PAGE_GAP;
        let page = ((at.y - PAGE_GAP) / stride).floor().max(0.0) as usize;
        let page = page.min(layout.page_count.saturating_sub(1));
        let local = point(
            at.x - self.page_left(layout),
            at.y - self.page_top(layout, page),
        );
        layout.hit(page, local)
    }

    /// The position under a point in window coordinates.
    fn window_hit(&self, at: Point<Pixels>) -> Option<(Position, bool)> {
        let layout = self.layout.clone()?;
        let content = at - self.viewport.origin + self.scroll;
        self.content_hit(&layout, content)
    }

    /// The cursor rectangle for a position, in window coordinates.
    fn window_caret(&self, pos: Position) -> Option<Bounds<Pixels>> {
        self.window_caret_at(pos, false)
    }

    /// The cursor rectangle for a position, at the end of the line above
    /// when `upstream` and the position is where a line wraps.
    fn window_caret_at(&self, pos: Position, upstream: bool) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let caret = layout.caret(pos, upstream)?;
        let origin = self.viewport.origin - self.scroll
            + point(
                self.page_left(layout) + caret.x,
                self.page_top(layout, caret.page) + caret.top,
            );
        Some(Bounds::new(origin, gpui_kit::size(px(1.), caret.height)))
    }

    fn clamp_scroll(&mut self, layout: &DocumentLayout) {
        let content = self.content_size(layout);
        let max_x = (content.width - self.viewport.size.width).max(px(0.));
        let max_y = (content.height - self.viewport.size.height).max(px(0.));
        self.scroll.x = self.scroll.x.clamp(px(0.), max_x);
        self.scroll.y = self.scroll.y.clamp(px(0.), max_y);
    }

    /// Lays out the document if it changed and prepares a frame. Called by
    /// the element before painting.
    pub(crate) fn prepare_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let fonts = self
            .fonts
            .get_or_insert_with(|| FontBook::new(window.text_system().all_font_names()))
            .clone();
        self.viewport = bounds;
        let key = (self.revision, self.zoom.to_bits());
        if self.layout.is_none() || self.layout_key != Some(key) {
            let layout = layout::layout_document(
                &self.doc,
                &fonts,
                window.text_system(),
                Scale(self.zoom),
                &mut self.cache,
            );
            self.layout = Some(Rc::new(layout));
            self.layout_key = Some(key);
        }
        let layout = self.layout.clone().expect("laid out above");
        let caret_metrics = self
            .pending
            .as_ref()
            .filter(|_| self.selection.is_collapsed())
            .and_then(|props| {
                let paragraph = self.doc.paragraph(self.selection.head.block)?;
                Some(layout::text_metrics(
                    &self.doc,
                    &fonts,
                    window.text_system(),
                    Scale(self.zoom),
                    paragraph,
                    props,
                ))
            });
        if self.selection.head != self.clamp(self.selection.head)
            || self.selection.anchor != self.clamp(self.selection.anchor)
        {
            self.selection = Selection {
                anchor: self.clamp(self.selection.anchor),
                head: self.clamp(self.selection.head),
                upstream: false,
            };
        }
        if self.autoscroll {
            self.autoscroll = false;
            if let Some(caret) = layout.caret(self.selection.head, self.selection.upstream) {
                let top = self.page_top(&layout, caret.page) + caret.top;
                let bottom = top + caret.height;
                let margin = px(24.).min(self.viewport.size.height / 4.);
                if top - margin < self.scroll.y {
                    self.scroll.y = top - margin;
                } else if bottom + margin > self.scroll.y + self.viewport.size.height {
                    self.scroll.y = bottom + margin - self.viewport.size.height;
                }
                let x = self.page_left(&layout) + caret.x;
                if x < self.scroll.x + margin {
                    self.scroll.x = x - margin;
                } else if x + margin > self.scroll.x + self.viewport.size.width {
                    self.scroll.x = x + margin - self.viewport.size.width;
                }
            }
        }
        self.clamp_scroll(&layout);
        let pages = (layout.page_count, self.current_page());
        if pages != self.pages_reported {
            self.pages_reported = pages;
            cx.emit(EditorEvent::PagesChanged);
        }
        let composition = self.composition.as_ref().map(|composition| {
            (
                Position::new(composition.block, composition.range.start),
                Position::new(composition.block, composition.range.end),
            )
        });
        let page_texts = if self.doc.header_footer().is_empty() && self.page_text.is_none() {
            Vec::new()
        } else {
            let stride = layout.geometry.height + PAGE_GAP;
            let first = ((self.scroll.y - PAGE_GAP) / stride).floor().max(0.0) as usize;
            let last = ((self.scroll.y + self.viewport.size.height) / stride).ceil() as usize;
            (first..=last.min(layout.page_count.saturating_sub(1)))
                .map(|page| {
                    let lines = layout::page_texts(
                        &self.doc,
                        &fonts,
                        window.text_system(),
                        Scale(self.zoom),
                        page,
                        layout.page_count,
                    );
                    (page, lines)
                })
                .collect()
        };
        Frame {
            page_left: self.page_left(&layout),
            content_size: self.content_size(&layout),
            layout,
            scroll: self.scroll,
            selection: self.selection,
            composition,
            matches: self.search.as_ref().map(|search| {
                let current = self.current_match(&search.matches);
                (search.matches.clone(), current)
            }),
            caret_metrics,
            images: self.gpui_images(),
            page_text_edit: self.page_text.as_ref().map(|edit| (edit.kind, edit.page)),
            page_text_height: page_text_height(Scale(self.zoom)),
            page_texts,
            column_cursor: self.column_hover.is_some()
                || matches!(self.drag, Some(Drag::Column { .. })),
            link_cursor: self.hovered_link.as_ref().is_some_and(|link| link.ready),
            column_guide: match self.drag {
                Some(Drag::Column { border, x }) => {
                    Some((border.page, x, border.top, border.bottom))
                }
                _ => None,
            },
            marks: self.marks_text(),
        }
    }

    /// The paragraphs' formatting marks while they show, kept while the
    /// document and the zoom stay the same.
    fn marks_text(&mut self) -> Option<DocumentMarks> {
        if !self.show_marks {
            self.marks_text = None;
            return None;
        }
        if let Some((revision, zoom, marks)) = &self.marks_text
            && *revision == self.revision
            && *zoom == self.zoom
        {
            return Some(marks.clone());
        }
        let scale = Scale(self.zoom);
        let marks: HashMap<BlockId, ParagraphMarks> = self
            .doc
            .blocks()
            .iter()
            .filter_map(|block| {
                let paragraph = block.as_paragraph()?;
                Some((block.id, paragraph_marks(&self.doc, paragraph, scale)))
            })
            .collect();
        let marks = Rc::new(marks);
        self.marks_text = Some((self.revision, self.zoom, marks.clone()));
        Some(marks)
    }

    /// The table column edge at a point in window coordinates: the right
    /// edge of a cell within three pixels of it.
    fn column_border_at(&self, at: Point<Pixels>) -> Option<ColumnBorder> {
        let layout = self.layout.as_ref()?;
        let geometry = layout.geometry;
        let content = at - self.viewport.origin + self.scroll;
        let stride = geometry.height + PAGE_GAP;
        let page = ((content.y - PAGE_GAP) / stride).floor();
        if page < 0.0 {
            return None;
        }
        let page = page as usize;
        let x = content.x - self.page_left(layout) - geometry.margin_left;
        let y = content.y - self.page_top(layout, page) - geometry.margin_top;
        let cell = layout.cells.iter().find(|cell| {
            cell.page == page
                && y >= cell.bounds.top()
                && y <= cell.bounds.bottom()
                && (x - cell.bounds.right()).abs() <= px(3.)
        })?;
        let (top, bottom) = layout
            .cells
            .iter()
            .filter(|other| other.table == cell.table && other.page == page)
            .fold(
                (cell.bounds.top(), cell.bounds.bottom()),
                |(top, bottom), other| {
                    (
                        top.min(other.bounds.top()),
                        bottom.max(other.bounds.bottom()),
                    )
                },
            );
        Some(ColumnBorder {
            table: cell.table,
            column: cell.column + cell.column_span - 1,
            page,
            x: geometry.margin_left + cell.bounds.right(),
            top: geometry.margin_top + top,
            bottom: geometry.margin_top + bottom,
        })
    }

    /// Moves a column edge by `delta` pixels: the column and the one after
    /// it share the change, or the last column takes it alone.
    fn resize_column(
        &mut self,
        border: ColumnBorder,
        delta: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(table) = self.doc.table(border.table) else {
            return;
        };
        // Tables wider than the text between the margins are drawn smaller.
        let content = self.doc.page().content_width();
        let fit = (content / table.width()).min(1.0);
        let points = f32::from(delta) / (layout::PX_PER_PT * self.zoom * fit);
        let mut widths: Vec<f32> = table.columns.iter().map(|column| column.width).collect();
        let column = border.column;
        if column >= widths.len() || points.abs() < 0.1 {
            return;
        }
        if column + 1 < widths.len() {
            let points = points
                .max(MIN_COLUMN_PT - widths[column])
                .min(widths[column + 1] - MIN_COLUMN_PT);
            widths[column] += points;
            widths[column + 1] -= points;
        } else {
            widths[column] = (widths[column] + points).max(MIN_COLUMN_PT);
        }
        let id = border.table;
        self.edit(EditKind::Other, window, cx, move |tx, selection| {
            tx.update_table(id, |grid| {
                for (column, width) in grid.columns.iter_mut().zip(&widths) {
                    column.width = *width;
                }
            })?;
            Ok(selection)
        });
    }

    /// The header or footer whose margin, at the top or the bottom of a
    /// page, holds a point in window coordinates, and its page.
    fn page_margin_at(&self, at: Point<Pixels>) -> Option<(PageTextKind, usize)> {
        let layout = self.layout.as_ref()?;
        let geometry = layout.geometry;
        let content = at - self.viewport.origin + self.scroll;
        let stride = geometry.height + PAGE_GAP;
        let page = ((content.y - PAGE_GAP) / stride).floor();
        if page < 0.0 || page as usize >= layout.page_count {
            return None;
        }
        let page = page as usize;
        let x = content.x - self.page_left(layout);
        let y = content.y - self.page_top(layout, page);
        if x < px(0.) || x > geometry.width {
            return None;
        }
        if y >= px(0.) && y < geometry.margin_top {
            Some((PageTextKind::Header, page))
        } else if y > geometry.margin_top + geometry.content_height && y <= geometry.height {
            Some((PageTextKind::Footer, page))
        } else {
            None
        }
    }

    /// Whether a header or footer is being edited on the page.
    pub fn is_editing_page_text(&self) -> bool {
        self.page_text.is_some()
    }

    /// Starts editing a header or footer on page `page`, as double-clicking
    /// it does: an input takes its place on the page, with its tools.
    pub fn edit_page_text(
        &mut self,
        kind: PageTextKind,
        page: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .page_text
            .as_ref()
            .is_some_and(|edit| edit.kind == kind && edit.page == page)
        {
            return;
        }
        self.commit_composition();
        let header_footer = self.doc.header_footer();
        let text = match kind {
            PageTextKind::Header => header_footer.header.as_ref(),
            PageTextKind::Footer => header_footer.footer.as_ref(),
        };
        let template = text
            .map(|text| text.template(FieldNames::Chinese))
            .unwrap_or_default();
        let alignment = text.map_or(Alignment::Center, |text| text.alignment);
        let placeholder = match kind {
            PageTextKind::Header => "页眉",
            PageTextKind::Footer => "页脚",
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(template)
        });
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.apply_page_text(window, cx),
                InputEvent::PressEnter { .. } => this.end_page_text_edit(window, cx),
                _ => {}
            });
        // The click that started this focuses the editor once it is handled,
        // so the input takes the focus after it, with the cursor at the end.
        let focus = input.clone();
        cx.defer_in(window, move |_, window, cx| {
            focus.update(cx, |input, cx| {
                let end = input.value().encode_utf16().count() as u32;
                input.set_cursor_position(
                    gpui_kit::component::input::Position::new(0, end),
                    window,
                    cx,
                );
            });
        });
        self.page_text = Some(PageTextEdit {
            kind,
            page,
            input,
            alignment,
            _subscription: subscription,
        });
        self.page_text_changed = false;
        cx.notify();
    }

    /// Stops editing the header or footer, and goes back to the body text.
    pub fn end_page_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_text.take().is_some() {
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn end_page_text_action(
        &mut self,
        _: &EndPageTextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_page_text_edit(window, cx);
    }

    /// Puts what the header or footer input holds into the document. The
    /// changes of one editing join one step to undo.
    fn apply_page_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.page_text.as_ref() else {
            return;
        };
        let template = edit.input.read(cx).value();
        let text = PageText::from_template(&template, edit.alignment);
        let mut header_footer = self.doc.header_footer().clone();
        match edit.kind {
            PageTextKind::Header => header_footer.header = Some(text),
            PageTextKind::Footer => header_footer.footer = Some(text),
        }
        self.set_page_text(header_footer, window, cx);
    }

    fn set_page_text(
        &mut self,
        header_footer: HeaderFooter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit(EditKind::PageText, window, cx, move |tx, selection| {
            tx.set_header_footer(header_footer)?;
            Ok(selection)
        }) {
            self.page_text_changed = true;
        }
    }

    fn set_page_text_alignment(
        &mut self,
        alignment: Alignment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.page_text.as_mut() else {
            return;
        };
        edit.alignment = alignment;
        let input = edit.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.apply_page_text(window, cx);
        cx.notify();
    }

    fn insert_page_field(
        &mut self,
        field: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.page_text.as_ref() else {
            return;
        };
        let input = edit.input.clone();
        input.update(cx, |input, cx| {
            input.insert(field, window, cx);
            input.focus(window, cx);
        });
    }

    fn toggle_different_first_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut header_footer = self.doc.header_footer().clone();
        header_footer.different_first_page = !header_footer.different_first_page;
        if let Some(edit) = self.page_text.as_ref() {
            // A header or footer still empty would be dropped with nothing
            // for the first page to leave out; keep the one being edited.
            let template = edit.input.read(cx).value();
            let text = PageText::from_template(&template, edit.alignment);
            match edit.kind {
                PageTextKind::Header => header_footer.header = Some(text),
                PageTextKind::Footer => header_footer.footer = Some(text),
            }
            let input = edit.input.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        self.set_page_text(header_footer, window, cx);
        cx.notify();
    }

    /// Where the header or footer being edited is, from the editor's
    /// top-left corner: its line on its page.
    fn page_text_bounds(&self) -> Option<(PageTextKind, Bounds<Pixels>)> {
        let edit = self.page_text.as_ref()?;
        let layout = self.layout.as_ref()?;
        let geometry = layout.geometry;
        let height = page_text_height(Scale(self.zoom));
        let page_top = self.page_top(layout, edit.page.min(layout.page_count - 1));
        let top = match edit.kind {
            PageTextKind::Header => page_top + geometry.header,
            PageTextKind::Footer => page_top + geometry.height - geometry.footer - height,
        };
        let left = self.page_left(layout) + geometry.margin_left;
        let origin = point(left, top) - self.scroll;
        Some((
            edit.kind,
            Bounds::new(origin, gpui_kit::size(geometry.content_width, height)),
        ))
    }

    /// The address of the link under the pointer, and how to open it, below
    /// the pointer as Word shows it.
    fn link_tip(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let link = self.hovered_link.as_ref()?;
        let hint = if !links::opens(&link.address) {
            "Kernova 只打开网页和邮件链接"
        } else if cfg!(target_os = "macos") {
            "按住 ⌘ 并单击可打开链接"
        } else {
            "按住 Ctrl 并单击可打开链接"
        };
        let theme = cx.theme();
        let (foreground, muted) = (theme.foreground, theme.muted_foreground);
        // Above the pointer near the bottom of the view.
        let below = link.at.y + px(72.) < self.viewport.size.height;
        let tip = neo_ui::floating(cx)
            .id("link-tip")
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1()
            .max_w(px(420.))
            .text_xs()
            .child(
                div()
                    .text_color(foreground)
                    .truncate()
                    .child(link.address.clone()),
            )
            .child(div().text_color(muted).child(hint));
        let x = (link.at.x + px(12.)).min((self.viewport.size.width - px(240.)).max(px(0.)));
        Some(
            div()
                .absolute()
                .left(x)
                .map(|this| {
                    if below {
                        this.top(link.at.y + px(20.))
                    } else {
                        this.bottom(self.viewport.size.height - link.at.y + px(8.))
                    }
                })
                .child(tip)
                .into_any_element(),
        )
    }

    /// The input of the header or footer being edited, on its page, and its
    /// tools beside it.
    fn page_text_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let edit = self.page_text.as_ref()?;
        let (kind, bounds) = self.page_text_bounds()?;
        let font_size = Scale(self.zoom).pt(layout::PAGE_TEXT_PT);
        let fonts = self.fonts.as_ref();
        let family = fonts.map(|fonts| fonts.east_asian(None));
        let different_first_page = self.doc.header_footer().different_first_page;
        let align_button = |id: &'static str, icon, label: &'static str, alignment: Alignment| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label)
                .selected(edit.alignment == alignment)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_page_text_alignment(alignment, window, cx)
                }))
        };
        let field_button = |id: &'static str, label: &'static str, field: &'static str| {
            Button::new(id).ghost().xsmall().label(label).on_click(
                cx.listener(move |this, _, window, cx| this.insert_page_field(field, window, cx)),
            )
        };
        let tools = neo_ui::floating(cx)
            .id("page-text-tools")
            .occlude()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .p_1()
            .child(field_button("page-text-page", "页码", "{页码}"))
            .child(field_button("page-text-pages", "总页数", "{总页数}"))
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(align_button(
                "page-text-left",
                gpui_kit::assets::IconName::TextAlignStart,
                "左对齐",
                Alignment::Left,
            ))
            .child(align_button(
                "page-text-center",
                gpui_kit::assets::IconName::TextAlignCenter,
                "居中",
                Alignment::Center,
            ))
            .child(align_button(
                "page-text-right",
                gpui_kit::assets::IconName::TextAlignEnd,
                "右对齐",
                Alignment::Right,
            ))
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(
                Checkbox::new("page-text-first-page")
                    .label("首页不同")
                    .checked(different_first_page)
                    .on_click(cx.listener(|this, _: &bool, window, cx| {
                        this.toggle_different_first_page(window, cx)
                    })),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(
                Button::new("page-text-close")
                    .ghost()
                    .xsmall()
                    .label(match kind {
                        PageTextKind::Header => "关闭页眉",
                        PageTextKind::Footer => "关闭页脚",
                    })
                    .tooltip("回到正文 (Esc)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.end_page_text_edit(window, cx)),
                    ),
            );
        let tools_gap = px(6.);
        let tools = match kind {
            PageTextKind::Header => div()
                .absolute()
                .left(bounds.left())
                .top(bounds.bottom() + tools_gap)
                .child(tools),
            // Above the footer: hung from a point just over it.
            PageTextKind::Footer => div()
                .absolute()
                .left(bounds.left())
                .top(bounds.top() - tools_gap)
                .h(px(0.))
                .child(div().absolute().bottom_0().left_0().child(tools)),
        };
        let align = match edit.alignment {
            Alignment::Center => TextAlign::Center,
            Alignment::Right => TextAlign::Right,
            _ => TextAlign::Left,
        };
        edit.input.update(cx, |input, cx| {
            input.set_editor_style(InputEditorStyle {
                foreground: element::ink_color(),
                muted_foreground: element::quiet_ink_color(),
                selection: element::selection_color(),
                caret: element::caret_color(),
                ..InputEditorStyle::default()
            });
            input.set_text_align(align, cx);
        });
        let input = div()
            .id("page-text-input")
            .occlude()
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .child(
                // The kit's unstyled input, in the ink of the page rather
                // than of the window's theme: the page stays white in dark
                // mode too.
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .text_size(font_size)
                    .line_height(bounds.size.height)
                    .text_color(element::ink_color())
                    .when_some(family, |input, family| input.font_family(family))
                    .child(gpui_kit::base::Input::new(&edit.input)),
            );
        Some(
            div()
                .key_context(PAGE_TEXT_CONTEXT)
                .on_action(cx.listener(Self::end_page_text_action))
                .absolute()
                .size_full()
                .top_0()
                .left_0()
                .child(input)
                .child(tools)
                .into_any_element(),
        )
    }

    /// The document's pictures as GPUI images, made again only for pictures
    /// that are new or changed.
    fn gpui_images(&mut self) -> Rc<HashMap<ImageId, Arc<gpui_kit::Image>>> {
        let pictures = self.doc.images();
        let current = pictures.len() == self.images.len()
            && pictures.iter().all(|(id, data)| {
                self.images
                    .get(id)
                    .is_some_and(|image| image.bytes() == &data.bytes[..])
            });
        if !current {
            let images = pictures
                .iter()
                .map(|(id, data)| {
                    let image =
                        gpui_kit::Image::from_bytes(gpui_format(data.format), data.bytes.to_vec());
                    (*id, Arc::new(image))
                })
                .collect();
            self.images = Rc::new(images);
        }
        self.images.clone()
    }

    // ----- Mouse ---------------------------------------------------------

    fn scrollbar_at(&self, at: Point<Pixels>) -> Option<Drag> {
        let layout = self.layout.as_ref()?;
        let content = self.content_size(layout);
        let viewport = self.viewport;
        if content.height > viewport.size.height && at.x >= viewport.right() - SCROLLBAR_WIDTH {
            let (thumb_top, _) = thumb(viewport.size.height, content.height, self.scroll.y);
            return Some(Drag::VerticalScrollbar {
                grab: at.y - viewport.top() - thumb_top,
            });
        }
        if content.width > viewport.size.width && at.y >= viewport.bottom() - SCROLLBAR_WIDTH {
            let (thumb_left, _) = thumb(viewport.size.width, content.width, self.scroll.x);
            return Some(Drag::HorizontalScrollbar {
                grab: at.x - viewport.left() - thumb_left,
            });
        }
        None
    }

    pub(crate) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        window.focus(&self.focus_handle, cx);
        self.commit_composition();
        if let Some(drag) = self.scrollbar_at(event.position) {
            let (vertical, horizontal) = self.thumb_lengths();
            let grab_inside = match drag {
                Drag::VerticalScrollbar { grab } => grab >= px(0.) && grab <= vertical,
                Drag::HorizontalScrollbar { grab } => grab >= px(0.) && grab <= horizontal,
                Drag::Text | Drag::Column { .. } => true,
            };
            let drag = if grab_inside {
                drag
            } else {
                // A click on the track centers the thumb there.
                match drag {
                    Drag::VerticalScrollbar { .. } => Drag::VerticalScrollbar {
                        grab: vertical / 2.,
                    },
                    Drag::HorizontalScrollbar { .. } => Drag::HorizontalScrollbar {
                        grab: horizontal / 2.,
                    },
                    other => other,
                }
            };
            self.drag = Some(drag);
            self.drag_scrollbar(drag, event.position, cx);
            return;
        }
        if event.modifiers.secondary(cx)
            && event.click_count == 1
            && let Some(address) = self.link_at(event.position)
        {
            if links::opens(&address) {
                cx.open_url(&address);
            }
            return;
        }
        if let Some(border) = self.column_border_at(event.position) {
            self.drag = Some(Drag::Column {
                border,
                x: border.x,
            });
            cx.notify();
            return;
        }
        let margin = self.page_margin_at(event.position);
        if let Some((kind, page)) = margin {
            // Double-clicking a header or footer edits it, as in Word; while
            // one is edited, a click goes to whichever is clicked.
            if event.click_count == 2 || self.page_text.is_some() {
                self.edit_page_text(kind, page, window, cx);
                return;
            }
        } else if self.page_text.is_some() {
            // A click in the body ends the editing and goes to the text.
            self.end_page_text_edit(window, cx);
        }
        let Some((pos, upstream)) = self.window_hit(event.position) else {
            return;
        };
        match event.click_count {
            0 | 1 => self.move_head(pos, upstream, event.modifiers.shift, window, cx),
            2 => {
                let text = self.paragraph_text(pos.block);
                let (start, end) = word_at(&text, pos.offset);
                self.select(
                    Selection {
                        anchor: Position::new(pos.block, start),
                        head: Position::new(pos.block, end),
                        upstream: false,
                    },
                    window,
                    cx,
                );
            }
            _ => {
                let len = self.paragraph_text(pos.block).len();
                self.select(
                    Selection {
                        anchor: Position::new(pos.block, 0),
                        head: Position::new(pos.block, len),
                        upstream: false,
                    },
                    window,
                    cx,
                );
            }
        }
        // A click keeps the view where it is, as in Word, even when the
        // cursor lands on text out of sight, such as the end of the text
        // above blank paper. Typing brings the cursor into view.
        self.autoscroll = false;
        self.drag = Some(Drag::Text);
    }

    pub(crate) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag else {
            let hover = self.column_border_at(event.position);
            if hover != self.column_hover {
                self.column_hover = hover;
                cx.notify();
            }
            let ready = event.modifiers.secondary(cx);
            let link = self.link_at(event.position);
            let same = match (&self.hovered_link, &link) {
                (Some(shown), Some(address)) => shown.address == *address && shown.ready == ready,
                (None, None) => true,
                _ => false,
            };
            if !same {
                // The address shows where the pointer met the link.
                let at = match &self.hovered_link {
                    Some(shown) if link.as_ref() == Some(&shown.address) => shown.at,
                    _ => event.position - self.viewport.origin,
                };
                self.hovered_link = link.map(|address| HoveredLink { address, at, ready });
                cx.notify();
            }
            return;
        };
        if self.hovered_link.take().is_some() {
            cx.notify();
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        match drag {
            Drag::Column { border, .. } => {
                let Some(layout) = self.layout.as_ref() else {
                    return;
                };
                let content = event.position - self.viewport.origin + self.scroll;
                let x = (content.x - self.page_left(layout)).clamp(px(0.), layout.geometry.width);
                self.drag = Some(Drag::Column { border, x });
                cx.notify();
            }
            Drag::Text => {
                if let Some((pos, upstream)) = self.window_hit(event.position)
                    && pos != self.selection.head
                {
                    self.move_head(pos, upstream, true, window, cx);
                    // Dragging past the edge of the view scrolls it.
                    self.autoscroll = !self.viewport.contains(&event.position);
                }
            }
            _ => self.drag_scrollbar(drag, event.position, cx),
        }
    }

    pub(crate) fn mouse_up(
        &mut self,
        _: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.drag.take() {
            Some(Drag::Column { border, x }) => {
                self.resize_column(border, x - border.x, window, cx);
                cx.notify();
            }
            // Text selected with the format painter in hand takes its format.
            Some(Drag::Text) => self.paint_selected(window, cx),
            other => self.drag = other,
        }
    }

    pub(crate) fn scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(px(40.));
        if event.modifiers.control || event.modifiers.platform {
            let step = if delta.y > px(0.) { 0.1 } else { -0.1 };
            if delta.y != px(0.) {
                self.set_zoom(self.zoom + step, cx);
            }
            return;
        }
        let (dx, dy) = if event.modifiers.shift && delta.x == px(0.) {
            (delta.y, px(0.))
        } else {
            (delta.x, delta.y)
        };
        self.scroll.x -= dx;
        self.scroll.y -= dy;
        if let Some(layout) = self.layout.clone() {
            self.clamp_scroll(&layout);
        }
        cx.notify();
    }

    /// Thumb lengths of the vertical and horizontal scroll bars.
    fn thumb_lengths(&self) -> (Pixels, Pixels) {
        let Some(layout) = self.layout.as_ref() else {
            return (px(0.), px(0.));
        };
        let content = self.content_size(layout);
        let (_, vertical) = thumb(self.viewport.size.height, content.height, self.scroll.y);
        let (_, horizontal) = thumb(self.viewport.size.width, content.width, self.scroll.x);
        (vertical, horizontal)
    }

    fn drag_scrollbar(&mut self, drag: Drag, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let content = self.content_size(&layout);
        match drag {
            Drag::VerticalScrollbar { grab } => {
                let track = self.viewport.size.height;
                let (_, length) = thumb(track, content.height, self.scroll.y);
                let top = at.y - self.viewport.top() - grab;
                let ratio = f32::from(top) / f32::from((track - length).max(px(1.)));
                self.scroll.y = (content.height - track).max(px(0.)) * ratio;
            }
            Drag::HorizontalScrollbar { grab } => {
                let track = self.viewport.size.width;
                let (_, length) = thumb(track, content.width, self.scroll.x);
                let left = at.x - self.viewport.left() - grab;
                let ratio = f32::from(left) / f32::from((track - length).max(px(1.)));
                self.scroll.x = (content.width - track).max(px(0.)) * ratio;
            }
            Drag::Text | Drag::Column { .. } => {}
        }
        self.clamp_scroll(&layout);
        cx.notify();
    }

    // ----- Editing core --------------------------------------------------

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
        self.history.record(transaction);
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

    // ----- Search --------------------------------------------------------

    /// Highlights where `query` occurs, as a find bar sets it; an empty
    /// query ends the search. Matches follow the document as it changes.
    pub fn set_search(&mut self, query: &str, case_sensitive: bool, cx: &mut Context<Self>) {
        self.search = (!query.is_empty()).then(|| Search {
            query: query.to_owned(),
            case_sensitive,
            matches: Rc::new(self.doc.find(query, case_sensitive)),
        });
        cx.notify();
    }

    /// Where the selection is among the search's matches, or `None` without
    /// a search.
    pub fn search_status(&self) -> Option<SearchStatus> {
        let search = self.search.as_ref()?;
        Some(SearchStatus {
            count: search.matches.len(),
            current: self.current_match(&search.matches),
        })
    }

    /// The match the selection covers exactly.
    fn current_match(&self, matches: &[Range]) -> Option<usize> {
        let (start, end) = self.ordered_selection();
        let selected = Range::new(start, end);
        matches.iter().position(|found| *found == selected)
    }

    /// Selects the first match after the selection, going back to the first
    /// one after the last. Returns false if nothing matches.
    pub fn select_next_match(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.step_match(true, window, cx)
    }

    /// Selects the last match before the selection, going round to the last
    /// one before the first. Returns false if nothing matches.
    pub fn select_previous_match(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.step_match(false, window, cx)
    }

    fn step_match(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(matches) = self.search.as_ref().map(|search| search.matches.clone()) else {
            return false;
        };
        if matches.is_empty() {
            return false;
        }
        let (start, _) = self.ordered_selection();
        let collapsed = self.selection.is_collapsed();
        let order = |found: &Range| self.doc.compare(found.start, start);
        let target = if forward {
            matches
                .iter()
                .find(|found| match order(found) {
                    Some(std::cmp::Ordering::Greater) => true,
                    Some(std::cmp::Ordering::Equal) => collapsed,
                    _ => false,
                })
                .unwrap_or(&matches[0])
        } else {
            matches
                .iter()
                .rev()
                .find(|found| order(found) == Some(std::cmp::Ordering::Less))
                .unwrap_or(&matches[matches.len() - 1])
        };
        self.goal_x = None;
        self.select(Selection::from_range(*target), window, cx);
        true
    }

    /// Replaces the selected match and selects the next one, or, if the
    /// selection is no match, selects the next match. Returns whether text
    /// was replaced. The replacement takes the formatting of the first
    /// character it replaces.
    pub fn replace_match(
        &mut self,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(matches) = self.search.as_ref().map(|search| search.matches.clone()) else {
            return false;
        };
        let Some(current) = self.current_match(&matches) else {
            self.step_match(true, window, cx);
            return false;
        };
        let found = matches[current];
        let replacement = replacement.to_owned();
        self.edit(EditKind::Other, window, cx, |tx, _| {
            let end = replace_range(tx, found, &replacement)?;
            Ok(Selection::collapsed(end))
        });
        self.step_match(true, window, cx);
        true
    }

    /// Replaces every match, as one step to undo, and returns how many were
    /// replaced.
    pub fn replace_all_matches(
        &mut self,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let Some(matches) = self.search.as_ref().map(|search| search.matches.clone()) else {
            return 0;
        };
        if matches.is_empty() {
            return 0;
        }
        let replacement = replacement.to_owned();
        let replaced = self.edit(EditKind::Other, window, cx, |tx, _| {
            // From the end, so the offsets of earlier matches stay valid.
            let mut last_end = None;
            for found in matches.iter().rev() {
                let end = replace_range(tx, *found, &replacement)?;
                last_end.get_or_insert(end);
            }
            Ok(Selection::collapsed(last_end.unwrap_or(tx.doc().start())))
        });
        if replaced { matches.len() } else { 0 }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modified = true;
        self.bump_revision();
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(EditorEvent::Edited);
    }

    /// Inserts typed or pasted text in place of the selection.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.contains('\n') {
            self.insert_plain_lines(&text, window, cx);
            return;
        }
        let pending = self.pending.take();
        self.edit(EditKind::Typing, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let props = pending.unwrap_or_else(|| props_at(tx.doc(), at));
            let end = tx.insert_text_with(at, &text, props)?;
            Ok(Selection::collapsed(end))
        });
    }

    /// Inserts text with line breaks as separate paragraphs in the style of
    /// the paragraph at the cursor.
    fn insert_plain_lines(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let template = tx.doc().paragraph(at.block).cloned().unwrap_or_default();
            let props = props_at(tx.doc(), at);
            let fragment: Vec<Paragraph> = text
                .split('\n')
                .map(|line| Paragraph {
                    runs: vec![Run::styled(line, props.clone())],
                    ..template.clone()
                })
                .collect();
            let end = tx.insert_fragment(at, fragment)?;
            Ok(Selection::collapsed(end))
        });
    }

    // ----- Input method --------------------------------------------------

    /// Keeps composed text: records it for undo and ends the composition.
    fn commit_composition(&mut self) {
        let Some(composition) = self.composition.take() else {
            return;
        };
        let start = Position::new(composition.block, composition.range.start);
        let end = Position::new(composition.block, composition.range.end);
        let mut transaction = composition.transaction;
        transaction.selection_before = Some(Range::collapsed(start));
        transaction.selection_after = Some(Range::collapsed(end));
        self.history.record(transaction);
        self.modified = true;
    }

    /// Takes composed text back out of the document, returning where it
    /// started.
    fn cancel_composition(&mut self) -> Option<Position> {
        let composition = self.composition.take()?;
        if let Err(error) = self.doc.apply(&composition.transaction.inverted()) {
            log::warn!("could not remove composed text: {error}");
        }
        self.bump_revision();
        Some(Position::new(composition.block, composition.range.start))
    }

    fn select_utf16(&mut self, range: std::ops::Range<usize>) {
        let block = self.selection.head.block;
        let text = self.paragraph_text(block);
        let start = utf16_to_byte(&text, range.start);
        let end = utf16_to_byte(&text, range.end);
        self.selection = Selection {
            anchor: Position::new(block, start),
            head: Position::new(block, end),
            upstream: false,
        };
    }

    // ----- Clipboard -----------------------------------------------------

    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        if self.selection.is_collapsed() {
            return false;
        }
        let Ok(fragment) = self.doc.copy_fragment(self.selection.range()) else {
            return false;
        };
        // Other programs get the text without the image characters.
        let text = fragment
            .iter()
            .map(|paragraph| paragraph.text().replace(IMAGE_CHAR, ""))
            .collect::<Vec<_>>()
            .join("\n");
        let used: std::collections::BTreeSet<ImageId> = fragment
            .iter()
            .flat_map(|paragraph| paragraph.images().map(|(_, image)| image.image))
            .collect();
        let images = used
            .into_iter()
            .filter_map(|id| {
                let data = self.doc.image(id)?;
                Some(ClipboardImage {
                    id,
                    format: data.format,
                    data: kernova_document::base64::encode(&data.bytes),
                })
            })
            .collect();
        cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata(
            text,
            ClipboardFragment {
                kernova: fragment,
                images,
            },
        ));
        true
    }

    /// Makes pasted paragraphs valid in this document: unknown styles become
    /// Normal and unknown lists are dropped.
    fn adopt(&self, mut fragment: Vec<Paragraph>) -> Vec<Paragraph> {
        let styles = self.doc.styles();
        for paragraph in &mut fragment {
            if styles.get(&paragraph.style).map(|s| s.kind)
                != Some(kernova_document::StyleKind::Paragraph)
            {
                paragraph.style = StyleId::NORMAL;
            }
            if paragraph
                .list
                .is_some_and(|list| self.doc.list(list.list).is_none())
            {
                paragraph.list = None;
            }
            for run in &mut paragraph.runs {
                let known = run.props.style.as_ref().is_none_or(|style| {
                    styles.get(style).map(|s| s.kind)
                        == Some(kernova_document::StyleKind::Character)
                });
                if !known {
                    run.props.style = None;
                }
            }
        }
        fragment
    }

    // ----- Paragraph helpers ---------------------------------------------

    fn selected_blocks(&self) -> Vec<BlockId> {
        let (start, end) = self.ordered_selection();
        let (Some(first), Some(last)) =
            (self.doc.index_of(start.block), self.doc.index_of(end.block))
        else {
            return Vec::new();
        };
        self.doc.blocks()[first..=last]
            .iter()
            .map(|block| block.id)
            .collect()
    }

    /// Effective character formatting of every run the selection covers.
    fn selected_run_props(&self) -> Vec<RunProps> {
        let (start, end) = self.ordered_selection();
        let mut result = Vec::new();
        for id in self.selected_blocks() {
            let Some(paragraph) = self.doc.paragraph(id) else {
                continue;
            };
            let from = if id == start.block { start.offset } else { 0 };
            let to = if id == end.block {
                end.offset
            } else {
                paragraph.len()
            };
            let mut offset = 0;
            for run in &paragraph.runs {
                let run_end = offset + run.text.len();
                if run_end > from && offset < to {
                    result.push(self.doc.effective_run_props(paragraph, &run.props));
                }
                offset = run_end;
            }
        }
        result
    }

    fn toggle_run_flag(
        &mut self,
        get: fn(&RunProps) -> Option<bool>,
        set: fn(&mut RunProps, Option<bool>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        if self.selection.is_collapsed() {
            let head = self.selection.head;
            let paragraph = self.doc.paragraph(head.block).cloned().unwrap_or_default();
            let mut props = self
                .pending
                .clone()
                .unwrap_or_else(|| paragraph.props_at(head.offset));
            let on = get(&self.doc.effective_run_props(&paragraph, &props)) == Some(true);
            set(&mut props, Some(!on));
            self.pending = Some(props);
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
            return;
        }
        let all_on = self
            .selected_run_props()
            .iter()
            .all(|props| get(props) == Some(true));
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            tx.format_text(selection.range(), |props| set(props, Some(!all_on)))?;
            Ok(selection)
        });
    }

    /// Changes the character formatting of the selected text, or, at a
    /// cursor, of the text typed next. Changes to the same selection made in
    /// quick succession are undone together.
    pub fn format_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut RunProps),
    ) {
        self.commit_composition();
        if self.selection.is_collapsed() {
            let head = self.selection.head;
            let mut props = self.pending.clone().unwrap_or_else(|| {
                self.doc
                    .paragraph(head.block)
                    .map(|paragraph| paragraph.props_at(head.offset))
                    .unwrap_or_default()
            });
            f(&mut props);
            self.pending = Some(props);
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
            return;
        }
        self.edit(EditKind::Formatting, window, cx, |tx, selection| {
            tx.format_text(selection.range(), &f)?;
            Ok(selection)
        });
    }

    fn set_style(&mut self, style: StyleId, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        let all_have = blocks
            .iter()
            .all(|id| self.doc.paragraph(*id).is_some_and(|p| p.style == style));
        let target = if all_have && style != StyleId::NORMAL {
            StyleId::NORMAL
        } else {
            style
        };
        self.restyle(blocks, target, window, cx);
    }

    fn restyle(
        &mut self,
        blocks: Vec<BlockId>,
        style: StyleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.set_paragraph_style(id, style.clone())?;
            }
            Ok(selection)
        });
    }

    fn toggle_list(&mut self, kind: ListKind, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        let doc = &self.doc;
        let kind_of = |id: &BlockId| {
            doc.paragraph(*id)
                .and_then(|p| p.list)
                .and_then(|list| doc.list(list.list))
                .map(|list| list.kind)
        };
        let all_in = blocks.iter().all(|id| kind_of(id) == Some(kind));
        // Continue the list just above, if it is of the same kind.
        let reuse = blocks
            .first()
            .and_then(|first| self.neighbour_block(*first, false))
            .and_then(|above| self.doc.paragraph(above).and_then(|p| p.list))
            .filter(|list| self.doc.list(list.list).map(|l| l.kind) == Some(kind))
            .map(|list| list.list);
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            if all_in {
                for id in blocks {
                    tx.set_list(id, None)?;
                }
                return Ok(selection);
            }
            let list = match reuse {
                Some(list) => list,
                None => tx.define_list(match kind {
                    ListKind::Bullet => kernova_document::ListDef::bullet(),
                    ListKind::Ordered => kernova_document::ListDef::ordered(1),
                })?,
            };
            for id in blocks {
                let level = tx
                    .doc()
                    .paragraph(id)
                    .and_then(|p| p.list)
                    .map_or(0, |list| list.level);
                tx.set_list(id, Some(ListRef { list, level }))?;
            }
            Ok(selection)
        });
    }

    /// The address of the link under `at`, in window coordinates: of the
    /// character the pointer is on, not merely the nearest one.
    fn link_at(&self, at: Point<Pixels>) -> Option<String> {
        if !self.viewport.contains(&at) || self.page_text.is_some() {
            return None;
        }
        let (pos, _) = self.window_hit(at)?;
        let paragraph = self.doc.paragraph(pos.block)?;
        let text = paragraph.text();
        let around = [
            (pos.offset, next_grapheme(&text, pos.offset)),
            (previous_grapheme(&text, pos.offset), pos.offset),
        ];
        for (start, end) in around {
            if start >= end {
                continue;
            }
            let Some(address) = paragraph.props_at(end).link else {
                continue;
            };
            let (Some(from), Some(to)) = (
                self.window_caret_at(Position::new(pos.block, start), false),
                self.window_caret_at(Position::new(pos.block, end), true),
            ) else {
                continue;
            };
            let (left, right) = (from.left().min(to.left()), from.left().max(to.left()));
            if at.x >= left && at.x <= right && at.y >= from.top() && at.y <= from.bottom() {
                return Some(address);
            }
        }
        None
    }

    /// What the 插入链接 dialog starts with. A cursor in a link selects the
    /// whole link, which the dialog then edits.
    pub fn link_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> LinkDraft {
        let head = self.selection.head;
        if self.selection.is_collapsed()
            && let Some((range, _)) = self
                .doc
                .paragraph(head.block)
                .and_then(|paragraph| links::link_range(paragraph, head.offset))
        {
            self.select(
                Selection {
                    anchor: Position::new(head.block, range.start),
                    head: Position::new(head.block, range.end),
                    upstream: false,
                },
                window,
                cx,
            );
        }
        let (start, end) = self.ordered_selection();
        if start.block != end.block {
            return LinkDraft::default();
        }
        let Some(paragraph) = self.doc.paragraph(start.block) else {
            return LinkDraft::default();
        };
        let text = paragraph.text()[start.offset..end.offset].to_owned();
        // The address every selected character links to.
        let mut addresses = Vec::new();
        let mut at = 0;
        for run in &paragraph.runs {
            let run_end = at + run.text.len();
            if at < end.offset && run_end > start.offset {
                addresses.push(run.props.link.clone());
            }
            at = run_end;
        }
        let address = match addresses.split_first() {
            Some((first, rest)) if rest.iter().all(|other| other == first) => first.clone(),
            _ => None,
        };
        LinkDraft {
            text: (!text.contains(IMAGE_CHAR)).then_some(text),
            address,
        }
    }

    /// Links the selection to `address`, or takes its links away when
    /// `address` is `None`. With `text`, the selection is replaced by it, or
    /// it is put in at the cursor; without, the selection is linked as it
    /// is. A link put in at the cursor without text shows its address.
    pub fn set_link(
        &mut self,
        text: Option<String>,
        address: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = self.ordered_selection();
        let Some(address) = address else {
            if start != end {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    tx.format_text(Range::new(start, end), links::unlink)?;
                    Ok(selection)
                });
            }
            return;
        };
        let current = (start.block == end.block)
            .then(|| self.paragraph_text(start.block)[start.offset..end.offset].to_owned());
        let text = text.filter(|text| !text.is_empty());
        let shown = match (&text, start == end) {
            (Some(text), _) if current.as_deref() != Some(text.as_str()) => Some(text.clone()),
            (None, true) => Some(address.clone()),
            _ => None,
        };
        match shown {
            Some(shown) => {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    // The formatting of the first character replaced, or of
                    // the text before the cursor.
                    let props_from = if start == end {
                        start
                    } else {
                        let text = tx.doc().paragraph(start.block).map(Paragraph::text);
                        let next =
                            text.map_or(start.offset, |text| next_grapheme(&text, start.offset));
                        Position::new(start.block, next)
                    };
                    let mut props = tx
                        .doc()
                        .paragraph(props_from.block)
                        .map(|paragraph| paragraph.props_at(props_from.offset))
                        .unwrap_or_default();
                    links::link(&mut props, &address);
                    let at = delete_selection(tx, selection)?;
                    let end = tx.insert_text_with(at, &shown, props)?;
                    Ok(Selection::collapsed(end))
                });
            }
            None => {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    tx.format_text(Range::new(start, end), |props| links::link(props, &address))?;
                    Ok(selection)
                });
            }
        }
    }

    /// The paragraph formatting at the cursor, as its style and its own
    /// formatting make it together.
    pub fn paragraph_format(&self) -> ParagraphProps {
        let (start, _) = self.ordered_selection();
        self.doc
            .paragraph(start.block)
            .map(|paragraph| self.doc.effective_paragraph_props(paragraph))
            .unwrap_or_default()
    }

    /// One character of the paragraph at the cursor, in points: the unit
    /// Chinese Word counts indents in, the font size of the paragraph's
    /// style.
    pub fn character_width(&self) -> f32 {
        let (start, _) = self.ordered_selection();
        self.doc
            .paragraph(start.block)
            .map_or(layout::DEFAULT_FONT_SIZE_PT, |paragraph| {
                character_width(&self.doc, paragraph)
            })
    }

    /// Changes the formatting of every selected paragraph, as one step to
    /// undo. `change` is given each paragraph's own formatting, the part
    /// that is not its style's.
    pub fn change_paragraphs(
        &mut self,
        change: impl Fn(&mut ParagraphProps),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocks = self.selected_blocks();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.update_paragraph(id, |p| change(&mut p.props))?;
            }
            Ok(selection)
        });
    }

    /// Sets the line spacing of the selected paragraphs.
    pub fn set_line_spacing(
        &mut self,
        spacing: LineSpacing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_paragraphs(|props| props.line_spacing = Some(spacing), window, cx);
    }

    /// Indents the selected paragraphs by two characters more or less, as
    /// Word's 增加缩进 and 减少缩进 do; list items move a level instead.
    fn change_indent(&mut self, deeper: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.change_list_level(deeper, window, cx) {
            return;
        }
        let changes: Vec<(BlockId, f32)> = self
            .selected_blocks()
            .into_iter()
            .filter_map(|id| {
                let paragraph = self.doc.paragraph(id)?;
                let left = self
                    .doc
                    .effective_paragraph_props(paragraph)
                    .indent_left
                    .unwrap_or(0.0);
                let step = INDENT_CHARACTERS * character_width(&self.doc, paragraph);
                let next = if deeper {
                    left + step
                } else {
                    (left - step).max(0.0)
                };
                (next != left).then_some((id, next))
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for (id, left) in changes {
                tx.update_paragraph(id, |p| p.props.indent_left = Some(left))?;
            }
            Ok(selection)
        });
    }

    pub fn increase_indent(
        &mut self,
        _: &IncreaseIndent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_indent(true, window, cx);
    }

    pub fn decrease_indent(
        &mut self,
        _: &DecreaseIndent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_indent(false, window, cx);
    }

    fn set_alignment(&mut self, alignment: Alignment, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.update_paragraph(id, |p| p.props.alignment = Some(alignment))?;
            }
            Ok(selection)
        });
    }

    /// Moves list items a level deeper or shallower. Returns false if the
    /// selection holds no list items.
    fn change_list_level(
        &mut self,
        deeper: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let blocks: Vec<BlockId> = self
            .selected_blocks()
            .into_iter()
            .filter(|id| self.doc.paragraph(*id).is_some_and(|p| p.list.is_some()))
            .collect();
        if blocks.is_empty() {
            return false;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                let Some(list) = tx.doc().paragraph(id).and_then(|p| p.list) else {
                    continue;
                };
                let level = if deeper {
                    Some((list.level + 1).min(MAX_LIST_LEVEL))
                } else {
                    list.level.checked_sub(1)
                };
                tx.set_list(id, level.map(|level| ListRef { level, ..list }))?;
            }
            Ok(selection)
        });
        true
    }

    fn delete_backward(&mut self, by_word: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_collapsed() {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                Ok(Selection::collapsed(delete_selection(tx, selection)?))
            });
            return;
        }
        let head = self.selection.head;
        let in_list = self
            .doc
            .paragraph(head.block)
            .is_some_and(|p| p.list.is_some());
        if head.offset == 0 && in_list {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                tx.set_list(head.block, None)?;
                Ok(selection)
            });
            return;
        }
        let from = self.step(head, false, by_word);
        if from == head {
            return;
        }
        if self.crosses_cells(from, head) {
            self.remove_empty_beside_table(head, from, window, cx);
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, _| {
            Ok(Selection::collapsed(tx.delete(Range::new(from, head))?))
        });
    }

    /// Whether two positions are in different table cells, or one in a
    /// table and the other not: Backspace and Delete do not join them.
    fn crosses_cells(&self, a: Position, b: Position) -> bool {
        let cell = |at: Position| self.doc.paragraph(at.block).and_then(|p| p.cell);
        cell(a) != cell(b)
    }

    /// Removes the empty paragraph at `at` that stands beside a table, as
    /// Backspace or Delete there does, and moves the cursor to `to`, into
    /// the table. A paragraph with text, in a cell or the last one, stays.
    fn remove_empty_beside_table(
        &mut self,
        at: Position,
        to: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removable = self
            .doc
            .paragraph(at.block)
            .is_some_and(|p| p.is_empty() && p.cell.is_none())
            && self
                .doc
                .blocks()
                .last()
                .is_some_and(|last| last.id != at.block);
        if removable {
            self.edit(EditKind::Other, window, cx, |tx, _| {
                tx.remove_block(at.block)?;
                Ok(Selection::collapsed(to))
            });
        }
    }

    fn delete_forward(&mut self, by_word: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_collapsed() {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                Ok(Selection::collapsed(delete_selection(tx, selection)?))
            });
            return;
        }
        let head = self.selection.head;
        let to = self.step(head, true, by_word);
        if to == head {
            return;
        }
        if self.crosses_cells(head, to) {
            self.remove_empty_beside_table(head, to, window, cx);
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, _| {
            Ok(Selection::collapsed(tx.delete(Range::new(head, to))?))
        });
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

    // ----- Actions -------------------------------------------------------

    fn move_left(&mut self, _: &MoveLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(false, false, false, window, cx);
    }
    fn move_right(&mut self, _: &MoveRight, window: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(true, false, false, window, cx);
    }
    fn move_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, false, window, cx);
    }
    fn move_down(&mut self, _: &MoveDown, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, false, window, cx);
    }
    fn move_word_left(&mut self, _: &MoveWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(false, true, false, window, cx);
    }
    fn move_word_right(&mut self, _: &MoveWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(true, true, false, window, cx);
    }
    fn move_line_start(&mut self, _: &MoveLineStart, window: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(false, false, window, cx);
    }
    fn move_line_end(&mut self, _: &MoveLineEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(true, false, window, cx);
    }
    fn move_document_start(
        &mut self,
        _: &MoveDocumentStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(false, false, window, cx);
    }
    fn move_document_end(
        &mut self,
        _: &MoveDocumentEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(true, false, window, cx);
    }
    fn page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        self.page(false, false, window, cx);
    }
    fn page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        self.page(true, false, window, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(false, false, true, window, cx);
    }
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(true, false, true, window, cx);
    }
    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, true, window, cx);
    }
    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, true, window, cx);
    }
    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(false, true, true, window, cx);
    }
    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(true, true, true, window, cx);
    }
    fn select_line_start(
        &mut self,
        _: &SelectLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_edge(false, true, window, cx);
    }
    fn select_line_end(&mut self, _: &SelectLineEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(true, true, window, cx);
    }
    fn select_document_start(
        &mut self,
        _: &SelectDocumentStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(false, true, window, cx);
    }
    fn select_document_end(
        &mut self,
        _: &SelectDocumentEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_edge(true, true, window, cx);
    }
    fn select_page_up(&mut self, _: &SelectPageUp, window: &mut Window, cx: &mut Context<Self>) {
        self.page(false, true, window, cx);
    }
    fn select_page_down(
        &mut self,
        _: &SelectPageDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(true, true, window, cx);
    }
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let selection = Selection {
            anchor: self.doc.start(),
            head: self.doc.end(),
            upstream: false,
        };
        self.select(selection, window, cx);
    }
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_backward(false, window, cx);
    }
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_forward(false, window, cx);
    }
    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_backward(true, window, cx);
    }
    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_forward(true, window, cx);
    }
    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let paragraph = tx.doc().paragraph(at.block).cloned().unwrap_or_default();
            // Enter in an empty list item ends the list, as in Word.
            if paragraph.list.is_some() && paragraph.is_empty() {
                tx.set_list(at.block, None)?;
                return Ok(Selection::collapsed(at));
            }
            Ok(Selection::collapsed(tx.split_block(at)?))
        });
    }
    fn line_break(&mut self, _: &LineBreak, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_break(kernova_document::LINE_BREAK, window, cx);
    }
    fn insert_page_break(
        &mut self,
        _: &InsertPageBreak,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_break(kernova_document::PAGE_BREAK, window, cx);
    }
    fn insert_break(&mut self, ch: char, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let props = props_at(tx.doc(), at);
            let end = tx.insert_text_with(at, &ch.to_string(), props)?;
            Ok(Selection::collapsed(end))
        });
    }
    fn tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_to_cell(true, window, cx) {
            return;
        }
        let at_item_start = self.selection.is_collapsed() && self.selection.head.offset == 0;
        let spans = !self.selection.is_collapsed()
            && self.selection.anchor.block != self.selection.head.block;
        if (at_item_start || spans) && self.change_list_level(true, window, cx) {
            return;
        }
        self.insert("\t", window, cx);
    }
    fn outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_to_cell(false, window, cx) {
            return;
        }
        self.change_list_level(false, window, cx);
    }

    /// Selects the text of the next or previous cell, as Tab and Shift+Tab
    /// do in a table. Tab in the last cell adds a row. False outside tables.
    fn move_to_cell(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        let head = self.selection.head;
        let Some(cell) = self.doc.paragraph(head.block).and_then(|p| p.cell) else {
            return false;
        };
        let Some(table) = self.doc.table(cell.table).cloned() else {
            return false;
        };
        let cells: Vec<CellRef> = table.cells(cell.table).collect();
        let Some(index) = cells.iter().position(|other| *other == cell) else {
            return false;
        };
        if forward && index + 1 == cells.len() {
            self.edit(EditKind::Other, window, cx, |tx, _| {
                let rows = tx.insert_rows(cell.table, table.rows.len(), 1)?;
                let first = CellRef {
                    table: cell.table,
                    row: rows[0],
                    column: table.columns[0].id,
                };
                let block = tx.doc().cell_blocks(first)[0];
                Ok(Selection::collapsed(Position::new(block, 0)))
            });
            return true;
        }
        let Some(target) = (if forward {
            Some(index + 1)
        } else {
            index.checked_sub(1)
        }) else {
            return true;
        };
        let Some(&target) = cells.get(target) else {
            return true;
        };
        let blocks = self.doc.cell_blocks(target);
        let (Some(&first), Some(&last)) = (blocks.first(), blocks.last()) else {
            return true;
        };
        let end = self.doc.paragraph(last).map_or(0, Paragraph::len);
        let selection = Selection {
            anchor: Position::new(first, 0),
            head: Position::new(last, end),
            upstream: false,
        };
        self.select(selection, window, cx);
        true
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.copy_selection(cx) {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                Ok(Selection::collapsed(delete_selection(tx, selection)?))
            });
        }
    }
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let fragment = item
            .metadata()
            .and_then(|json| serde_json::from_str::<ClipboardFragment>(json).ok())
            .filter(|fragment| !fragment.kernova.is_empty());
        let picture = item.entries().iter().find_map(|entry| match entry {
            gpui_kit::ClipboardEntry::Image(image) => ImageData::from_bytes(image.bytes().to_vec()),
            _ => None,
        });
        if let Some(fragment) = fragment {
            let pictures = fragment.images;
            let fragment = self.adopt(fragment.kernova);
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                let fragment = adopt_pictures(tx, fragment, pictures)?;
                let at = delete_selection(tx, selection)?;
                Ok(Selection::collapsed(tx.insert_fragment(at, fragment)?))
            });
        } else if let Some(picture) = picture {
            self.insert_picture(picture, window, cx);
        } else if let Some(text) = item.text() {
            self.insert(&text, window, cx);
        }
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
    pub fn toggle_bold(&mut self, _: &ToggleBold, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_run_flag(|p| p.bold, |p, v| p.bold = v, window, cx);
    }
    pub fn toggle_italic(&mut self, _: &ToggleItalic, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_run_flag(|p| p.italic, |p, v| p.italic = v, window, cx);
    }
    pub fn toggle_underline(
        &mut self,
        _: &ToggleUnderline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_run_flag(|p| p.underline, |p, v| p.underline = v, window, cx);
    }
    pub fn toggle_strikethrough(
        &mut self,
        _: &ToggleStrikethrough,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_run_flag(|p| p.strikethrough, |p, v| p.strikethrough = v, window, cx);
    }
    pub fn style_normal(&mut self, _: &StyleNormal, window: &mut Window, cx: &mut Context<Self>) {
        self.set_style(StyleId::NORMAL, window, cx);
    }
    pub fn style_heading1(
        &mut self,
        _: &StyleHeading1,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_style(StyleId::heading(1), window, cx);
    }
    pub fn style_heading2(
        &mut self,
        _: &StyleHeading2,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_style(StyleId::heading(2), window, cx);
    }
    pub fn style_heading3(
        &mut self,
        _: &StyleHeading3,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_style(StyleId::heading(3), window, cx);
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

    /// Inserts a picture in place of the selection, at its natural size made
    /// smaller to fit between the margins.
    pub fn insert_picture(&mut self, data: ImageData, window: &mut Window, cx: &mut Context<Self>) {
        let max_width = self.doc.page().content_width();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let image = InlineImage::fitting(ImageId(0), &data, max_width);
            let id = tx.add_image(data)?;
            Ok(Selection::collapsed(
                tx.insert_image(at, InlineImage { image: id, ..image })?,
            ))
        });
    }

    /// Inserts an empty table of `rows` by `columns` in place of the
    /// selection, as wide as the text between the margins, and puts the
    /// cursor in its first cell. Nothing happens in a table.
    pub fn insert_table(
        &mut self,
        rows: usize,
        columns: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = self.doc.page().content_width();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let (_, first) = tx.insert_table(at, TableDef::new(rows, columns, width))?;
            Ok(Selection::collapsed(first))
        });
    }

    /// Changes the table the selection is in. Nothing happens outside one.
    pub fn table_command(
        &mut self,
        command: TableCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = self.ordered_selection();
        let cell_at = |at: Position| self.doc.paragraph(at.block).and_then(|p| p.cell);
        let Some(first) = cell_at(start) else {
            return;
        };
        let id = first.table;
        let last = cell_at(end)
            .filter(|cell| cell.table == id)
            .unwrap_or(first);
        let Some(table) = self.doc.table(id).cloned() else {
            return;
        };
        let (Some((row0, column0)), Some((row1, column1))) =
            (table.cell_index(first), table.cell_index(last))
        else {
            return;
        };
        // The rows and columns the selected cells take, merged ones whole.
        let (first_rows, first_columns) = table.area_at(row0, column0);
        let (last_rows, last_columns) = table.area_at(row1, column1);
        let rows = first_rows.start.min(last_rows.start)..first_rows.end.max(last_rows.end);
        let columns =
            first_columns.start.min(last_columns.start)..first_columns.end.max(last_columns.end);
        let row_ids: Vec<u32> = table.rows[rows.clone()].iter().map(|r| r.id).collect();
        let column_ids: Vec<u32> = table.columns[columns.clone()]
            .iter()
            .map(|c| c.id)
            .collect();
        // The start of a cell after the change, or of what is there now.
        let start_of = |tx: &Tx<'_>, row: usize, column: usize| -> Position {
            let grid = tx.doc().table(id);
            let cell = grid.and_then(|grid| {
                let row = row.min(grid.rows.len().checked_sub(1)?);
                let column = column.min(grid.columns.len().checked_sub(1)?);
                grid.anchor(grid.cell_at(id, row, column)?)
            });
            match cell.and_then(|cell| tx.doc().cell_blocks(cell).first().copied()) {
                Some(block) => Position::new(block, 0),
                None => tx.doc().start(),
            }
        };
        self.edit(EditKind::Other, window, cx, move |tx, selection| {
            Ok(match command {
                TableCommand::InsertRowAbove => {
                    tx.insert_rows(id, rows.start, rows.len())?;
                    Selection::collapsed(start_of(tx, rows.start, column0))
                }
                TableCommand::InsertRowBelow => {
                    tx.insert_rows(id, rows.end, rows.len())?;
                    Selection::collapsed(start_of(tx, rows.end, column0))
                }
                TableCommand::InsertColumnLeft => {
                    tx.insert_columns(id, columns.start, columns.len())?;
                    Selection::collapsed(start_of(tx, row0, columns.start))
                }
                TableCommand::InsertColumnRight => {
                    tx.insert_columns(id, columns.end, columns.len())?;
                    Selection::collapsed(start_of(tx, row0, columns.end))
                }
                TableCommand::DeleteRows if row_ids.len() == table.rows.len() => {
                    Selection::collapsed(tx.remove_table(id)?)
                }
                TableCommand::DeleteRows => {
                    tx.remove_rows(id, &row_ids)?;
                    Selection::collapsed(start_of(tx, rows.start, column0))
                }
                TableCommand::DeleteColumns if column_ids.len() == table.columns.len() => {
                    Selection::collapsed(tx.remove_table(id)?)
                }
                TableCommand::DeleteColumns => {
                    tx.remove_columns(id, &column_ids)?;
                    Selection::collapsed(start_of(tx, row0, columns.start))
                }
                TableCommand::DeleteTable => Selection::collapsed(tx.remove_table(id)?),
                TableCommand::ToggleHeaderRows => {
                    let all = table.rows[rows.clone()].iter().all(|row| row.header);
                    tx.update_table(id, |grid| {
                        for row in &mut grid.rows[rows.clone()] {
                            row.header = !all;
                        }
                    })?;
                    selection
                }
                TableCommand::ToggleBorders => {
                    tx.update_table(id, |grid| grid.borders = !grid.borders)?;
                    selection
                }
                TableCommand::MergeCells => {
                    tx.merge_cells(id, rows.clone(), columns.clone())?;
                    Selection::collapsed(start_of(tx, rows.start, columns.start))
                }
                TableCommand::SplitCell => {
                    tx.split_cell(id, row0, column0)?;
                    Selection::collapsed(start_of(tx, row0, column0))
                }
            })
        });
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

    /// Gives the selected paragraphs a paragraph style. Unlike the heading
    /// shortcuts, applying the style they already have keeps it.
    pub fn apply_style(&mut self, style: StyleId, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        self.restyle(blocks, style, window, cx);
    }
    pub fn toggle_bullet_list(
        &mut self,
        _: &ToggleBulletList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_list(ListKind::Bullet, window, cx);
    }
    pub fn toggle_numbered_list(
        &mut self,
        _: &ToggleNumberedList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_list(ListKind::Ordered, window, cx);
    }
    pub fn align_left(&mut self, _: &AlignLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Left, window, cx);
    }
    pub fn align_center(&mut self, _: &AlignCenter, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Center, window, cx);
    }
    pub fn align_right(&mut self, _: &AlignRight, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Right, window, cx);
    }
    pub fn align_justify(&mut self, _: &AlignJustify, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Justify, window, cx);
    }
    pub fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom + 0.1, cx);
    }
    pub fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom - 0.1, cx);
    }
    pub fn zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(1.0, cx);
    }
    pub fn undo_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo(&Undo, window, cx);
    }
    pub fn redo_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.redo(&Redo, window, cx);
    }
    pub fn cut_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cut(&Cut, window, cx);
    }
    pub fn copy_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
    }
    pub fn paste_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste(&Paste, window, cx);
    }
    pub fn select_all_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_all(&SelectAll, window, cx);
    }
    pub fn insert_page_break_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_page_break(&InsertPageBreak, window, cx);
    }

    /// Zooms so that a page is as wide as the view, as Word's 页宽 does.
    pub fn zoom_to_page_width(&mut self, cx: &mut Context<Self>) {
        let room = self.viewport.size.width - PAGE_GAP * 2. - SCROLLBAR_WIDTH;
        let page = layout::Scale(1.0).pt(self.doc.page().width);
        if room > px(0.) && page > px(0.) {
            self.fit_zoom(room / page, cx);
        }
    }

    /// Zooms so that a whole page shows, as Word's 单页 does.
    pub fn zoom_to_whole_page(&mut self, cx: &mut Context<Self>) {
        let room = self.viewport.size - gpui_kit::size(PAGE_GAP * 2., PAGE_GAP * 2.);
        let page = self.doc.page();
        let (width, height) = (
            layout::Scale(1.0).pt(page.width),
            layout::Scale(1.0).pt(page.height),
        );
        if room.width > px(0.) && room.height > px(0.) && width > px(0.) && height > px(0.) {
            self.fit_zoom((room.width / width).min(room.height / height), cx);
        }
    }

    /// Sets a zoom worked out to fit the view, a whole per cent below it so
    /// that what is meant to fit does.
    fn fit_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = ((zoom * 100.0).floor() / 100.0).clamp(MIN_ZOOM, MAX_ZOOM);
        if zoom != self.zoom {
            let ratio = zoom / self.zoom;
            self.scroll = point(self.scroll.x * ratio, self.scroll.y * ratio);
            self.zoom = zoom;
            self.autoscroll = true;
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
        }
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

/// The height of a header or footer line on the page.
fn page_text_height(scale: Scale) -> Pixels {
    scale.pt(layout::PAGE_TEXT_PT * 1.6)
}

/// Input method support. The text the platform sees is the paragraph the
/// cursor is in, measured in UTF-16 code units.
impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.paragraph_text(self.selection.head.block);
        let start = utf16_to_byte(&text, range_utf16.start);
        let end = utf16_to_byte(&text, range_utf16.end).max(start);
        adjusted_range.replace(byte_to_utf16(&text, start)..byte_to_utf16(&text, end));
        Some(text[start..end].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let Selection { anchor, head, .. } = self.selection;
        let text = self.paragraph_text(head.block);
        let head16 = byte_to_utf16(&text, head.offset);
        if anchor.block != head.block {
            return Some(UTF16Selection {
                range: head16..head16,
                reversed: false,
            });
        }
        let anchor16 = byte_to_utf16(&text, anchor.offset);
        Some(UTF16Selection {
            range: anchor16.min(head16)..anchor16.max(head16),
            reversed: head16 < anchor16,
        })
    }

    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        let composition = self.composition.as_ref()?;
        if composition.block != self.selection.head.block {
            return None;
        }
        let text = self.paragraph_text(composition.block);
        Some(
            byte_to_utf16(&text, composition.range.start)
                ..byte_to_utf16(&text, composition.range.end),
        )
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(start) = self.cancel_composition() {
            self.selection = Selection::collapsed(start);
        } else if let Some(range) = range_utf16 {
            self.select_utf16(range);
        }
        if text.is_empty() {
            if !self.selection.is_collapsed() {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    Ok(Selection::collapsed(delete_selection(tx, selection)?))
                });
            } else {
                cx.notify();
            }
            return;
        }
        self.insert(text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = match self.cancel_composition() {
            Some(start) => start,
            None => {
                if let Some(range) = range_utf16 {
                    self.select_utf16(range);
                }
                if !self.selection.is_collapsed() {
                    self.edit(EditKind::Other, window, cx, |tx, selection| {
                        Ok(Selection::collapsed(delete_selection(tx, selection)?))
                    });
                }
                self.selection.head
            }
        };
        if new_text.is_empty() {
            self.selection = Selection::collapsed(at);
            self.bump_revision();
            cx.notify();
            return;
        }
        let props = self
            .pending
            .clone()
            .unwrap_or_else(|| props_at(&self.doc, at));
        match self
            .doc
            .edit(Origin::User, |tx| tx.insert_text_with(at, new_text, props))
        {
            Ok((end, transaction)) => {
                self.composition = Some(Composition {
                    block: at.block,
                    range: at.offset..end.offset,
                    transaction,
                });
                self.modified = true;
                let head = match new_selected_range {
                    Some(range) => {
                        let offset = at.offset + utf16_to_byte(new_text, range.end);
                        Position::new(at.block, offset)
                    }
                    None => end,
                };
                self.selection = Selection::collapsed(head);
            }
            Err(error) => log::warn!("could not show composed text: {error}"),
        }
        self.bump_revision();
        self.autoscroll = true;
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let block = self.selection.head.block;
        let text = self.paragraph_text(block);
        let offset = utf16_to_byte(&text, range_utf16.start);
        self.window_caret(Position::new(block, offset))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (pos, _) = self.window_hit(point)?;
        if pos.block != self.selection.head.block {
            return None;
        }
        Some(byte_to_utf16(&self.paragraph_text(pos.block), pos.offset))
    }
}

/// Deletes the selection, if any, and returns where it was.
/// Replaces the text of `range`, within one paragraph, keeping the
/// formatting of its first character. Returns the end of the replacement.
fn replace_range(tx: &mut Tx<'_>, range: Range, replacement: &str) -> Result<Position, EditError> {
    let paragraph = tx
        .doc()
        .paragraph(range.start.block)
        .ok_or(EditError::BlockNotFound(range.start.block))?;
    let first = next_grapheme(&paragraph.text(), range.start.offset);
    let props = paragraph.props_at(first);
    let at = tx.delete(range)?;
    tx.insert_text_with(at, replacement, props)
}

/// Gives pasted images pictures of this document: the same picture if the
/// document has it under the same id, else a copy added from the clipboard.
/// Images whose picture neither has are dropped.
fn adopt_pictures(
    tx: &mut Tx<'_>,
    mut fragment: Vec<Paragraph>,
    pictures: Vec<ClipboardImage>,
) -> Result<Vec<Paragraph>, EditError> {
    let mut ids: HashMap<ImageId, ImageId> = HashMap::new();
    for picture in pictures {
        let Some(bytes) = kernova_document::base64::decode(&picture.data) else {
            continue;
        };
        let same = tx
            .doc()
            .image(picture.id)
            .is_some_and(|data| data.bytes[..] == bytes[..]);
        let id = if same {
            picture.id
        } else {
            tx.add_image(ImageData::new(picture.format, bytes))?
        };
        ids.insert(picture.id, id);
    }
    for paragraph in &mut fragment {
        for run in &mut paragraph.runs {
            if let Some(image) = &mut run.props.image {
                match ids.get(&image.image) {
                    Some(id) => image.image = *id,
                    None if tx.doc().image(image.image).is_some() => {}
                    None => run.text.clear(),
                }
            }
        }
        paragraph.normalize();
    }
    Ok(fragment)
}

fn gpui_format(format: ImageFormat) -> gpui_kit::ImageFormat {
    match format {
        ImageFormat::Png => gpui_kit::ImageFormat::Png,
        ImageFormat::Jpeg => gpui_kit::ImageFormat::Jpeg,
        ImageFormat::Gif => gpui_kit::ImageFormat::Gif,
        ImageFormat::Bmp => gpui_kit::ImageFormat::Bmp,
        ImageFormat::Webp => gpui_kit::ImageFormat::Webp,
        ImageFormat::Tiff => gpui_kit::ImageFormat::Tiff,
        ImageFormat::Svg => gpui_kit::ImageFormat::Svg,
    }
}

fn delete_selection(tx: &mut Tx<'_>, selection: Selection) -> Result<Position, EditError> {
    if selection.is_collapsed() {
        Ok(selection.head)
    } else {
        tx.delete(selection.range())
    }
}

/// The formatting text typed at `at` takes. Text typed at either end of a
/// link is not part of it, as in Word.
fn props_at(doc: &Document, at: Position) -> RunProps {
    doc.paragraph(at.block)
        .map(|paragraph| {
            let mut props = paragraph.props_at(at.offset);
            if props.link.is_some() && !links::is_inside_link(paragraph, at.offset) {
                links::unlink(&mut props);
            }
            props
        })
        .unwrap_or_default()
}

/// The link under the pointer.
struct HoveredLink {
    address: String,
    /// Where the pointer met it, relative to the view.
    at: Point<Pixels>,
    /// Whether Ctrl is held, so that a click opens it.
    ready: bool,
}

/// Start and length of a scroll bar thumb along a track.
pub(crate) fn thumb(track: Pixels, content: Pixels, scroll: Pixels) -> (Pixels, Pixels) {
    if content <= track || content <= px(0.) {
        return (px(0.), track);
    }
    let length = (track * (f32::from(track) / f32::from(content)))
        .max(px(32.))
        .min(track);
    let ratio = f32::from(scroll) / f32::from(content - track);
    ((track - length) * ratio.clamp(0.0, 1.0), length)
}

fn previous_grapheme(text: &str, offset: usize) -> usize {
    text[..offset]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(index, _)| index)
}

fn next_grapheme(text: &str, offset: usize) -> usize {
    text[offset..]
        .graphemes(true)
        .next()
        .map_or(offset, |grapheme| offset + grapheme.len())
}

fn previous_word(text: &str, offset: usize) -> usize {
    text[..offset]
        .split_word_bound_indices()
        .rev()
        .find(|(_, word)| !word.trim().is_empty())
        .map_or(0, |(index, _)| index)
}

fn next_word(text: &str, offset: usize) -> usize {
    let mut words = text[offset..].split_word_bound_indices().peekable();
    let Some((_, first)) = words.next() else {
        return offset;
    };
    let mut end = offset + first.len();
    while let Some((index, word)) = words.peek() {
        if word.trim().is_empty() {
            end = offset + index + word.len();
            words.next();
        } else {
            break;
        }
    }
    end
}

/// The word around an offset, for double-click.
fn word_at(text: &str, offset: usize) -> (usize, usize) {
    for (index, word) in text.split_word_bound_indices() {
        let end = index + word.len();
        if offset < end || end == text.len() {
            return (index, end);
        }
    }
    (offset, offset)
}

fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        if units >= utf16 {
            return index;
        }
        units += ch.len_utf16();
    }
    text.len()
}

fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())]
        .chars()
        .map(char::len_utf16)
        .sum()
}

/// How far 增加缩进 and 减少缩进 move a paragraph, in characters.
const INDENT_CHARACTERS: f32 = 2.0;

/// One character of `paragraph` in points: the font size of its style.
fn character_width(doc: &Document, paragraph: &Paragraph) -> f32 {
    doc.effective_run_props(paragraph, &RunProps::default())
        .font_size
        .unwrap_or(layout::DEFAULT_FONT_SIZE_PT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_marks_take_their_characters_size_and_colour() {
        let red = Color::rgb(0xFF, 0, 0);
        let big_red = RunProps {
            font_size: Some(20.0),
            color: Some(red),
            ..RunProps::default()
        };
        let picture = RunProps {
            image: Some(InlineImage {
                image: ImageId(1),
                width: 300.0,
                height: 200.0,
            }),
            ..RunProps::default()
        };
        let mut builder = Document::builder();
        builder.push(
            Paragraph::new()
                .with_run(Run::new("黑字 "))
                .with_run(Run::styled("红 字", big_red)),
        );
        builder.push(Paragraph::new().with_run(Run::styled(IMAGE_CHAR.to_string(), picture)));
        let doc = builder.build();
        let scale = Scale(1.0);
        let paragraphs: Vec<&Paragraph> = doc
            .blocks()
            .iter()
            .filter_map(|block| block.as_paragraph())
            .collect();

        let text = paragraph_marks(&doc, paragraphs[0], scale);
        let black_space = text.chars[&"黑字".len()];
        assert_eq!(black_space.size, scale.pt(10.5));
        assert_eq!(black_space.color, element::mark_color(None));
        let red_space = text.chars[&"黑字 红".len()];
        assert_eq!(red_space.size, scale.pt(20.0));
        assert_eq!(red_space.color, element::mark_color(Some(red)));
        assert_eq!(text.end, red_space, "¶ as the paragraph ends");

        // A paragraph of only a picture: ¶ is the text's size, as in Word,
        // not the picture's height.
        let image = paragraph_marks(&doc, paragraphs[1], Scale(2.0));
        assert_eq!(image.end.size, Scale(2.0).pt(10.5));
        assert!(image.chars.is_empty());
    }

    #[test]
    fn utf16_offsets() {
        let text = "a中😀b";
        assert_eq!(byte_to_utf16(text, 0), 0);
        assert_eq!(byte_to_utf16(text, 1), 1);
        assert_eq!(byte_to_utf16(text, 4), 2);
        assert_eq!(byte_to_utf16(text, 8), 4);
        assert_eq!(utf16_to_byte(text, 4), 8);
        assert_eq!(utf16_to_byte(text, 2), 4);
        assert_eq!(utf16_to_byte(text, 99), text.len());
    }

    #[test]
    fn word_motion() {
        let text = "hello world  again";
        assert_eq!(next_word(text, 0), 6);
        assert_eq!(next_word(text, 6), 13);
        assert_eq!(previous_word(text, 13), 6);
        assert_eq!(previous_word(text, 6), 0);
        assert_eq!(word_at(text, 2), (0, 5));
        assert_eq!(next_grapheme("👍🏽x", 0), "👍🏽".len());
        assert_eq!(previous_grapheme("中文", 6), 3);
    }

    #[test]
    fn scrollbar_thumb() {
        let (start, length) = thumb(px(100.), px(400.), px(150.));
        assert_eq!(length, px(32.).max(px(25.)));
        assert!(start > px(0.) && start < px(100.) - length);
        assert_eq!(thumb(px(100.), px(50.), px(0.)), (px(0.), px(100.)));
    }
}
