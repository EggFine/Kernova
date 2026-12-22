//! Editing a shape's text on the slide, as PowerPoint does. A click on a
//! placeholder or a text box, without a drag, puts the caret where it was;
//! a double click on any shape with text picks the word there; Enter or F2
//! on a selected shape takes all its text. Typing goes in (with an input
//! method too), Enter starts a paragraph and Shift+Enter a line, the arrow
//! keys, Home and End move (with Shift they select, as a drag does), Tab and
//! Shift+Tab change the paragraphs' level, Ctrl+C, Ctrl+X and Ctrl+V copy,
//! cut and paste the text, and Esc stops, leaving the shape selected. A
//! burst of typing in one shape is one step to undo.
//!
//! A table's cells are edited the same way: a click in a cell puts the
//! caret there, typing with the table selected goes into its first cell,
//! Tab and Shift+Tab go to the next and previous cell (taking its text,
//! and Tab in the last cell adds a row), and the arrow keys go on into the
//! cell beside when the caret is at the edge of its text.
//!
//! Formatting (Ctrl+B and the 开始 tab's 字体 and 段落) goes to the text
//! selected, or to what is typed next at the caret, or, when no text is
//! being edited, to all the text of the selected shapes.

use super::text_ops::{self, Spot};
use super::{EditKind, PresentationWindow};
use gpui_kit::*;
use kernova_editor::slide_view::{ShapeText, cell_at, cell_text, shape_text, table_heights};
use kernova_slides::{
    Alignment, Bullet, MAX_LEVEL, RunFormat, Shape, ShapeId, ShapeKind, SlideId, Spacing, Table,
    TableCell, TextParagraph, VerticalAnchor,
};
use std::ops::Range;

actions!(
    kernova_presentation,
    [
        EditText,
        StopEditing,
        TextBackspace,
        TextDelete,
        TextNewParagraph,
        TextLineBreak,
        TextLeft,
        TextRight,
        TextUp,
        TextDown,
        TextHome,
        TextEnd,
        TextStart,
        TextFinish,
        TextSelectLeft,
        TextSelectRight,
        TextSelectUp,
        TextSelectDown,
        TextSelectHome,
        TextSelectEnd,
        TextSelectAll,
        TextCopy,
        TextCut,
        TextPaste,
        TextIndent,
        TextOutdent,
        ToggleBold,
        ToggleItalic,
        ToggleUnderline,
        ToggleStrike,
        GrowFont,
        ShrinkFont,
        AlignLeft,
        AlignCentre,
        AlignRight,
        Justify,
        ClearFormatting
    ]
);

/// The slide while a shape's text is being edited.
const TEXT: &str = "SlideView && Text";

pub(super) fn bind_keys(cx: &mut App, key: impl Fn(&'static str, &'static str) -> &'static str) {
    use super::SLIDE_CONTEXT;
    let objects = "SlideView && Objects";
    cx.bind_keys([
        KeyBinding::new("enter", EditText, Some(objects)),
        KeyBinding::new("f2", EditText, Some(objects)),
        // Formatting goes to the text being edited or the selected shapes.
        KeyBinding::new(key("cmd-b", "ctrl-b"), ToggleBold, Some(SLIDE_CONTEXT)),
        KeyBinding::new(key("cmd-i", "ctrl-i"), ToggleItalic, Some(SLIDE_CONTEXT)),
        KeyBinding::new(key("cmd-u", "ctrl-u"), ToggleUnderline, Some(SLIDE_CONTEXT)),
        KeyBinding::new(
            key("cmd-shift-.", "ctrl-shift-."),
            GrowFont,
            Some(SLIDE_CONTEXT),
        ),
        KeyBinding::new(
            key("cmd-shift-,", "ctrl-shift-,"),
            ShrinkFont,
            Some(SLIDE_CONTEXT),
        ),
        KeyBinding::new(key("cmd-l", "ctrl-l"), AlignLeft, Some(SLIDE_CONTEXT)),
        KeyBinding::new(key("cmd-e", "ctrl-e"), AlignCentre, Some(SLIDE_CONTEXT)),
        KeyBinding::new(key("cmd-r", "ctrl-r"), AlignRight, Some(SLIDE_CONTEXT)),
        KeyBinding::new(key("cmd-j", "ctrl-j"), Justify, Some(SLIDE_CONTEXT)),
        KeyBinding::new(
            key("cmd-space", "ctrl-space"),
            ClearFormatting,
            Some(SLIDE_CONTEXT),
        ),
        // While editing text, bound last so that they come before the
        // shapes' own.
        KeyBinding::new("escape", StopEditing, Some(TEXT)),
        KeyBinding::new("backspace", TextBackspace, Some(TEXT)),
        KeyBinding::new("delete", TextDelete, Some(TEXT)),
        KeyBinding::new("enter", TextNewParagraph, Some(TEXT)),
        KeyBinding::new("shift-enter", TextLineBreak, Some(TEXT)),
        KeyBinding::new("f2", StopEditing, Some(TEXT)),
        KeyBinding::new("left", TextLeft, Some(TEXT)),
        KeyBinding::new("right", TextRight, Some(TEXT)),
        KeyBinding::new("up", TextUp, Some(TEXT)),
        KeyBinding::new("down", TextDown, Some(TEXT)),
        KeyBinding::new("home", TextHome, Some(TEXT)),
        KeyBinding::new("end", TextEnd, Some(TEXT)),
        KeyBinding::new(key("cmd-up", "ctrl-home"), TextStart, Some(TEXT)),
        KeyBinding::new(key("cmd-down", "ctrl-end"), TextFinish, Some(TEXT)),
        KeyBinding::new("shift-left", TextSelectLeft, Some(TEXT)),
        KeyBinding::new("shift-right", TextSelectRight, Some(TEXT)),
        KeyBinding::new("shift-up", TextSelectUp, Some(TEXT)),
        KeyBinding::new("shift-down", TextSelectDown, Some(TEXT)),
        KeyBinding::new("shift-home", TextSelectHome, Some(TEXT)),
        KeyBinding::new("shift-end", TextSelectEnd, Some(TEXT)),
        KeyBinding::new(key("cmd-a", "ctrl-a"), TextSelectAll, Some(TEXT)),
        KeyBinding::new(key("cmd-c", "ctrl-c"), TextCopy, Some(TEXT)),
        KeyBinding::new(key("cmd-x", "ctrl-x"), TextCut, Some(TEXT)),
        KeyBinding::new(key("cmd-v", "ctrl-v"), TextPaste, Some(TEXT)),
        KeyBinding::new("tab", TextIndent, Some(TEXT)),
        KeyBinding::new("shift-tab", TextOutdent, Some(TEXT)),
        KeyBinding::new("alt-shift-right", TextIndent, Some(TEXT)),
        KeyBinding::new("alt-shift-left", TextOutdent, Some(TEXT)),
        // The shapes' own keys do nothing to the text while it is edited.
        KeyBinding::new(key("cmd-d", "ctrl-d"), NoAction, Some(TEXT)),
        KeyBinding::new(key("cmd-left", "ctrl-left"), TextLeft, Some(TEXT)),
        KeyBinding::new(key("cmd-right", "ctrl-right"), TextRight, Some(TEXT)),
    ]);
}

/// The words around the caret: of the text it is in, and of the table with
/// that cell.
pub(super) struct TypingPlace {
    table: Vec<Vec<String>>,
    paragraphs: Vec<String>,
}

fn words(paragraphs: &[TextParagraph]) -> Vec<String> {
    let text = |paragraph: &TextParagraph| {
        let runs = paragraph.runs.iter().map(|run| run.text.as_str());
        runs.collect()
    };
    paragraphs.iter().map(text).collect()
}

fn table_words(table: &Table) -> Vec<Vec<String>> {
    let cell = |cell: &TableCell| words(&cell.text.paragraphs).join("\n");
    let rows = table.rows.iter();
    rows.map(|row| row.cells.iter().map(cell).collect())
        .collect()
}

/// Where the item at `at` is after others were put in or taken out before or
/// behind it; `None` when it cannot be told.
fn place_now<T: PartialEq>(was: &[T], now: &[T], at: usize) -> Option<usize> {
    let item = was.get(at)?;
    if was.len() == now.len() && now[at] == *item || now.starts_with(&was[..=at]) {
        return Some(at);
    }
    let behind = &was[at..];
    now.ends_with(behind).then(|| now.len() - behind.len())
}

/// The text being edited: which shape's, the caret and the other end of
/// the selection, and what typing takes.
pub(super) struct TextEdit {
    pub(super) shape: ShapeId,
    /// The row and column of the table cell edited, in a table.
    pub(super) cell: Option<(usize, usize)>,
    slide: SlideId,
    pub(super) caret: Spot,
    pub(super) anchor: Spot,
    /// Where the caret stays across the line when going up and down, in
    /// points from the text box's left.
    goal: Option<f32>,
    /// Formatting for what is typed next at the caret: Ctrl+B with nothing
    /// selected, say.
    pending: Option<RunFormat>,
    /// Text an input method is composing, still to be confirmed.
    marked: Option<(Spot, Spot)>,
    /// A drag is selecting text.
    pub(super) selecting: bool,
}

impl TextEdit {
    fn selection(&self) -> (Spot, Spot) {
        if self.anchor <= self.caret {
            (self.anchor, self.caret)
        } else {
            (self.caret, self.anchor)
        }
    }

    fn collapsed(&self) -> bool {
        self.anchor == self.caret
    }
}

/// What the slide area draws for the text being edited: the selection and
/// the caret, in the slide's points.
#[derive(Clone, Default)]
pub(super) struct TextMarks {
    pub(super) highlight: Vec<[(f32, f32); 4]>,
    pub(super) caret: Option<((f32, f32), (f32, f32))>,
    /// An input method's composition, underlined.
    pub(super) composing: Vec<[(f32, f32); 4]>,
}

/// Where the caret goes in a cell moved to.
#[derive(Clone, Copy)]
enum Landing {
    /// All its text selected, as Tab does.
    All,
    Start,
    End,
    /// On its first line, or its last, nearest `x` on the slide.
    Near {
        x: f32,
        top: bool,
    },
}

/// Which cell beside the one edited.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Before,
    After,
    Up,
    Down,
}

/// Whether a shape has text to edit: its own, or its table's cells.
pub(super) fn has_text(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Geometry(_) | ShapeKind::Table(_))
}

/// Whether a click on the shape, without a drag, puts the caret in its
/// text: placeholders, text boxes and tables' cells, as in PowerPoint.
pub(super) fn clicks_into_text(shape: &Shape) -> bool {
    match &shape.kind {
        ShapeKind::Geometry(geometry) => shape.placeholder.is_some() || geometry.text_box,
        ShapeKind::Table(_) => true,
        ShapeKind::Picture(_) => false,
    }
}

/// The table a shape is, if it is one.
fn table_of(shape: &Shape) -> Option<&kernova_slides::Table> {
    match &shape.kind {
        ShapeKind::Table(table) => Some(table),
        _ => None,
    }
}

fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut count = 0;
    for (index, ch) in text.char_indices() {
        if count >= utf16 {
            return index;
        }
        count += ch.len_utf16();
    }
    text.len()
}

fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].encode_utf16().count()
}

impl PresentationWindow {
    pub(super) fn editing_shape(&self) -> Option<ShapeId> {
        let edit = self.text.as_ref()?;
        let slide = self.presentation.slides().get(self.current)?;
        (slide.id == edit.slide && slide.shape(edit.shape).is_some()).then_some(edit.shape)
    }

    pub(super) fn is_editing(&self) -> bool {
        self.editing_shape().is_some()
    }

    /// The table and the cell in it whose text is edited.
    pub(super) fn editing_cell(&self) -> Option<(ShapeId, usize, usize)> {
        let id = self.editing_shape()?;
        let (row, column) = self.text.as_ref()?.cell?;
        Some((id, row, column))
    }

    /// The paragraphs of a shape's text, or of one of its table's cells.
    fn paragraphs_of(
        &self,
        id: ShapeId,
        cell: Option<(usize, usize)>,
    ) -> Option<Vec<TextParagraph>> {
        let shape = self.shape_on_slide(id)?;
        let body = match cell {
            Some((row, column)) => &table_of(shape)?.cell(row, column)?.text,
            None => shape.text()?,
        };
        let mut paragraphs = body.paragraphs.clone();
        if paragraphs.is_empty() {
            paragraphs.push(TextParagraph::default());
        }
        Some(paragraphs)
    }

    fn edited_paragraphs(&self) -> Option<Vec<TextParagraph>> {
        let id = self.editing_shape()?;
        self.paragraphs_of(id, self.text.as_ref()?.cell)
    }

    /// Whether an input method has text of its own in the shape, not
    /// confirmed yet, and the user is there to confirm it.
    pub(super) fn is_composing(&self, window: &Window) -> bool {
        self.text.as_ref().is_some_and(|edit| edit.marked.is_some())
            && window.is_window_active()
            && self.focus.is_focused(window)
    }

    /// Where the caret is, to find that place again when something else than
    /// the user has changed the slide.
    pub(super) fn typing_place(&self) -> Option<TypingPlace> {
        let edit = self.text.as_ref()?;
        let table = edit
            .cell
            .and_then(|_| table_of(self.shape_on_slide(edit.shape)?));
        Some(TypingPlace {
            table: table.map(table_words).unwrap_or_default(),
            paragraphs: words(&self.edited_paragraphs()?),
        })
    }

    /// Puts the caret back where it was once something else has changed the
    /// slide: in the same words, wherever those are now. Stops editing when
    /// they are gone, or what is typed next would go into others.
    pub(super) fn keep_caret_in_text(&mut self, was: Option<TypingPlace>, cx: &mut Context<Self>) {
        if self.text.is_none() {
            return;
        }
        if self.find_place(was).is_none() {
            self.stop_editing(cx);
        }
    }

    fn find_place(&mut self, was: Option<TypingPlace>) -> Option<()> {
        let was = was?;
        let edit = self.text.as_ref()?;
        let (shape, mut cell) = (edit.shape, edit.cell);
        if let Some((row, column)) = &mut cell {
            let now = table_words(table_of(self.shape_on_slide(shape)?)?);
            let columns = |rows: &[Vec<String>]| -> Vec<Vec<String>> {
                let count = rows.first().map_or(0, Vec::len);
                let column = |at| rows.iter().filter_map(|row| row.get(at).cloned()).collect();
                (0..count).map(column).collect()
            };
            let (across, across_now) = (columns(&was.table), columns(&now));
            if across.len() == across_now.len() {
                *row = place_now(&was.table, &now, *row)?;
            } else {
                *column = place_now(&across, &across_now, *column)?;
            }
        }
        let paragraphs = self.paragraphs_of(shape, cell)?;
        let now = words(&paragraphs);
        let edit = self.text.as_mut()?;
        for spot in [&mut edit.caret, &mut edit.anchor] {
            spot.0 = place_now(&was.paragraphs, &now, spot.0)?;
            *spot = text_ops::clamp(&paragraphs, *spot);
        }
        edit.cell = cell;
        Some(())
    }

    /// How many pixels a point of the slide shows as.
    fn slide_scale(&self) -> f32 {
        let bounds = self.objects.bounds.get();
        let (width, _) = kernova_editor::slide_view::slide_points(&self.presentation);
        (f32::from(bounds.size.width) / width.max(1.0)).max(0.01)
    }

    /// Where a shape's text, or one of its cells', lies on the slide.
    fn layout_of(
        &self,
        id: ShapeId,
        cell: Option<(usize, usize)>,
        window: &Window,
    ) -> Option<ShapeText> {
        let scale = self.slide_scale();
        match cell {
            Some(cell) => cell_text(
                &self.presentation,
                self.current,
                id,
                cell,
                &self.fonts,
                scale,
                window,
            ),
            None => shape_text(
                &self.presentation,
                self.current,
                id,
                &self.fonts,
                scale,
                window,
            ),
        }
    }

    /// The edited text's lines on the slide, as the slide shows them now.
    fn edited_layout(&self, window: &Window) -> Option<ShapeText> {
        let id = self.editing_shape()?;
        self.layout_of(id, self.text.as_ref()?.cell, window)
    }

    /// Starts editing `shape`'s text, selecting from `anchor` to `caret`.
    pub(super) fn start_editing(
        &mut self,
        shape: ShapeId,
        anchor: Spot,
        caret: Spot,
        cx: &mut Context<Self>,
    ) {
        self.start_editing_in(shape, None, anchor, caret, cx);
    }

    /// Starts editing the text of a table's cell, selecting from `anchor`
    /// to `caret`.
    pub(super) fn start_editing_cell(
        &mut self,
        shape: ShapeId,
        (row, column): (usize, usize),
        anchor: Spot,
        caret: Spot,
        cx: &mut Context<Self>,
    ) {
        self.start_editing_in(shape, Some((row, column)), anchor, caret, cx);
    }

    fn start_editing_in(
        &mut self,
        shape: ShapeId,
        cell: Option<(usize, usize)>,
        anchor: Spot,
        caret: Spot,
        cx: &mut Context<Self>,
    ) {
        let Some(slide) = self.presentation.slides().get(self.current) else {
            return;
        };
        let slide_id = slide.id;
        // A table's text is in its cells, the first of them unless another
        // is named.
        let cell = self
            .shape_on_slide(shape)
            .and_then(table_of)
            .map(|table| cell.map_or((0, 0), |(r, c)| table.owner(r, c)));
        let Some(paragraphs) = self.paragraphs_of(shape, cell) else {
            return;
        };
        let (anchor, caret) = (
            text_ops::clamp(&paragraphs, anchor),
            text_ops::clamp(&paragraphs, caret),
        );
        self.text = Some(TextEdit {
            shape,
            cell,
            slide: slide_id,
            caret,
            anchor,
            goal: None,
            pending: None,
            marked: None,
            selecting: false,
        });
        self.select_shapes(vec![shape], cx);
        // A new burst of typing begins.
        self.last_edit = None;
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if self.text.take().is_some() {
            self.last_edit = None;
            cx.notify();
        }
    }

    /// Starts editing a shape's text at a point of the slide: the caret
    /// there, or the word there for a double click.
    pub(super) fn edit_at(
        &mut self,
        shape: ShapeId,
        at: (f32, f32),
        word: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cell = cell_at(
            &self.presentation,
            self.current,
            shape,
            at,
            &self.fonts,
            window,
        );
        self.start_editing_in(shape, cell, (0, 0), (0, 0), cx);
        let Some(layout) = self.edited_layout(window) else {
            return;
        };
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        let spot = text_ops::clamp(&paragraphs, layout.spot_at(at.0, at.1));
        let (anchor, caret) = if word {
            text_ops::word(&paragraphs, spot)
        } else {
            (spot, spot)
        };
        if let Some(edit) = &mut self.text {
            edit.anchor = anchor;
            edit.caret = caret;
        }
        cx.notify();
    }

    /// A press on the shape whose text is edited: moves the caret there, or
    /// with Shift selects to there, and starts selecting by dragging.
    pub(super) fn text_press(
        &mut self,
        at: (f32, f32),
        extend: bool,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // In a table, a press in another cell edits that one.
        if let Some((id, row, column)) = self.editing_cell() {
            let pressed = cell_at(
                &self.presentation,
                self.current,
                id,
                at,
                &self.fonts,
                window,
            );
            if pressed.is_some_and(|cell| cell != (row, column)) {
                self.edit_at(id, at, clicks == 2, window, cx);
                if let Some(edit) = &mut self.text {
                    edit.selecting = clicks < 2;
                }
                return;
            }
        }
        let Some(layout) = self.edited_layout(window) else {
            return;
        };
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        let spot = text_ops::clamp(&paragraphs, layout.spot_at(at.0, at.1));
        let Some(edit) = &mut self.text else {
            return;
        };
        edit.marked = None;
        edit.goal = None;
        edit.pending = None;
        if clicks >= 3 {
            edit.anchor = (spot.0, 0);
            edit.caret = (spot.0, paragraphs[spot.0].text().len());
        } else if clicks == 2 {
            let (from, to) = text_ops::word(&paragraphs, spot);
            edit.anchor = from;
            edit.caret = to;
        } else {
            edit.caret = spot;
            if !extend {
                edit.anchor = spot;
            }
            edit.selecting = true;
        }
        cx.notify();
    }

    pub(super) fn text_drag(
        &mut self,
        at: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.text.as_ref().is_some_and(|edit| edit.selecting) {
            return;
        }
        let Some(layout) = self.edited_layout(window) else {
            return;
        };
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        let spot = text_ops::clamp(&paragraphs, layout.spot_at(at.0, at.1));
        if let Some(edit) = &mut self.text
            && edit.caret != spot
        {
            edit.caret = spot;
            cx.notify();
        }
    }

    pub(super) fn text_release(&mut self) {
        if let Some(edit) = &mut self.text {
            edit.selecting = false;
        }
    }

    pub(super) fn is_selecting_text(&self) -> bool {
        self.text.as_ref().is_some_and(|edit| edit.selecting)
    }

    /// The selection and caret to draw.
    pub(super) fn text_marks(&self, window: &Window) -> TextMarks {
        let Some(edit) = &self.text else {
            return TextMarks::default();
        };
        let Some(layout) = self.edited_layout(window) else {
            return TextMarks::default();
        };
        let (from, to) = edit.selection();
        let mut marks = TextMarks {
            highlight: if edit.collapsed() {
                Vec::new()
            } else {
                layout.highlight(from, to)
            },
            caret: layout.caret(edit.caret),
            composing: Vec::new(),
        };
        if let Some((start, end)) = edit.marked {
            marks.composing = layout.highlight(start, end);
        }
        marks
    }

    // ----- Changing the text ----------------------------------------------------

    /// Changes the edited text: `change` gets its paragraphs and the edit,
    /// whose caret and selection it moves. Typing merges into one step to
    /// undo; anything else is a step of its own.
    fn change_text(
        &mut self,
        typing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<TextParagraph>, &mut TextEdit),
    ) {
        let (Some(id), Some(mut paragraphs)) = (self.editing_shape(), self.edited_paragraphs())
        else {
            return;
        };
        let Some(mut edit) = self.text.take() else {
            return;
        };
        change(&mut paragraphs, &mut edit);
        if paragraphs.is_empty() {
            paragraphs.push(TextParagraph::default());
        }
        edit.caret = text_ops::clamp(&paragraphs, edit.caret);
        edit.anchor = text_ops::clamp(&paragraphs, edit.anchor);
        let cell = edit.cell;
        let kind = match (typing, cell) {
            (false, _) => EditKind::Other,
            (true, None) => EditKind::Text(id),
            (true, Some((row, column))) => EditKind::Cell(id, row, column),
        };
        let result = match cell {
            None => {
                let fitted = self.fitted_frame(id, &paragraphs, window);
                self.edit(kind, window, cx, |tx| {
                    tx.set_paragraphs(id, paragraphs)?;
                    if let Some(frame) = fitted {
                        tx.set_frame(id, frame)?;
                    }
                    Ok(())
                })
            }
            Some(cell) => {
                let fitted = self.fitted_table(id, cell, &paragraphs, window);
                self.edit(kind, window, cx, |tx| {
                    tx.set_cell_paragraphs(id, cell.0, cell.1, paragraphs)?;
                    if let Some(frame) = fitted {
                        tx.set_frame(id, frame)?;
                    }
                    Ok(())
                })
            }
        };
        self.text = Some(edit);
        if let Err(error) = result {
            self.notify(super::Toast::error(error.to_string()), window, cx);
        }
        cx.notify();
    }

    /// A text box's frame grown or shrunk to fit `paragraphs`, as
    /// PowerPoint's 根据文字调整形状大小 does: `None` for other shapes, or
    /// when it fits already.
    fn fitted_frame(
        &self,
        id: ShapeId,
        paragraphs: &[TextParagraph],
        window: &Window,
    ) -> Option<kernova_slides::Frame> {
        let slide = self.presentation.slides().get(self.current)?;
        let shape = slide.shape(id)?;
        let ShapeKind::Geometry(geometry) = &shape.kind else {
            return None;
        };
        if !geometry.text_box || shape.frame.rotation != 0.0 {
            return None;
        }
        // Lay the new text out in a copy of the presentation.
        let mut trial = (*self.presentation).clone();
        let (_, _) = trial
            .edit(kernova_slides::Origin::User, |tx| {
                tx.set_paragraphs(id, paragraphs.to_vec())
            })
            .ok()?;
        let layout = shape_text(&trial, self.current, id, &self.fonts, 1.0, window)?;
        // The text, and PowerPoint's insets of 0.05 inch above and below.
        let wanted = ((layout.height() + 7.2) * 12_700.0).round() as i64;
        let frame = shape.frame;
        ((wanted - frame.height).abs() > 6_350).then_some(kernova_slides::Frame {
            height: wanted.max(12_700),
            ..frame
        })
    }

    /// A table's frame as tall as its rows will be with a cell's text made
    /// `paragraphs`: rows grow to fit their cells' text, and shrink back
    /// to their own height. `None` when it fits already.
    fn fitted_table(
        &self,
        id: ShapeId,
        (row, column): (usize, usize),
        paragraphs: &[TextParagraph],
        window: &Window,
    ) -> Option<kernova_slides::Frame> {
        let frame = self.shape_on_slide(id)?.frame;
        let mut trial = (*self.presentation).clone();
        trial
            .edit(kernova_slides::Origin::User, |tx| {
                tx.set_cell_paragraphs(id, row, column, paragraphs.to_vec())
            })
            .ok()?;
        let heights = table_heights(&trial, self.current, id, &self.fonts, window)?;
        let wanted = (heights.iter().sum::<f32>() * 12_700.0).round() as i64;
        ((wanted - frame.height).abs() > 6_350).then_some(kernova_slides::Frame {
            height: wanted.max(12_700),
            ..frame
        })
    }

    /// Types `typed` over the selection, in the formatting the caret has
    /// (or what is pending there).
    fn type_text(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.first_typing();
        self.change_text(true, window, cx, |paragraphs, edit| {
            let (from, to) = edit.selection();
            let empty = paragraphs.iter().all(|paragraph| paragraph.runs.is_empty());
            let format = edit.pending.take().unwrap_or_else(|| {
                if empty {
                    first
                } else {
                    text_ops::format_at(paragraphs, from)
                }
            });
            let at = text_ops::delete(paragraphs, from, to);
            let end = text_ops::insert(paragraphs, at, typed, &format);
            edit.caret = end;
            edit.anchor = end;
            edit.goal = None;
        });
    }

    /// How the first text typed in an empty shape looks: the theme's first
    /// light colour on a dark fill, as PowerPoint's shapes write it, unless
    /// it is a placeholder or a text box, whose text comes from the master.
    fn first_typing(&self) -> RunFormat {
        let Some(shape) = self.editing_shape().and_then(|id| self.shape_on_slide(id)) else {
            return RunFormat::default();
        };
        let ShapeKind::Geometry(geometry) = &shape.kind else {
            return RunFormat::default();
        };
        let dark = geometry.fill.is_some_and(|fill| {
            0.299 * f32::from(fill.r) + 0.587 * f32::from(fill.g) + 0.114 * f32::from(fill.b)
                < 150.0
        });
        if shape.placeholder.is_none() && !geometry.text_box && dark {
            RunFormat {
                color: Some(self.presentation.theme().colors.light1),
                ..RunFormat::default()
            }
        } else {
            RunFormat::default()
        }
    }

    fn delete_selection_or(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change_text(true, window, cx, |paragraphs, edit| {
            let (mut from, mut to) = edit.selection();
            if from == to {
                if forward {
                    to = text_ops::after(paragraphs, to);
                } else {
                    from = text_ops::before(paragraphs, from);
                }
            }
            let at = text_ops::delete(paragraphs, from, to);
            edit.caret = at;
            edit.anchor = at;
            edit.goal = None;
        });
    }

    pub(super) fn text_backspace(
        &mut self,
        _: &TextBackspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_selection_or(false, window, cx);
    }

    pub(super) fn text_delete(
        &mut self,
        _: &TextDelete,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_selection_or(true, window, cx);
    }

    pub(super) fn text_new_paragraph(
        &mut self,
        _: &TextNewParagraph,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.type_text("\n", window, cx);
    }

    pub(super) fn text_line_break(
        &mut self,
        _: &TextLineBreak,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.type_text("\u{b}", window, cx);
    }

    /// Tab and Shift+Tab: the paragraphs the selection touches a level
    /// deeper or higher, as PowerPoint's 提高/降低列表级别.
    fn change_level(&mut self, deeper: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change_text(false, window, cx, |paragraphs, edit| {
            let (from, to) = edit.selection();
            for index in text_ops::paragraphs_between(from, to) {
                if let Some(paragraph) = paragraphs.get_mut(index) {
                    paragraph.level = if deeper {
                        (paragraph.level + 1).min(MAX_LEVEL)
                    } else {
                        paragraph.level.saturating_sub(1)
                    };
                }
            }
        });
    }

    pub(super) fn text_indent(
        &mut self,
        _: &TextIndent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_cell().is_some() {
            self.tab_to_cell(true, window, cx);
            return;
        }
        self.change_level(true, window, cx);
    }

    pub(super) fn text_outdent(
        &mut self,
        _: &TextOutdent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_cell().is_some() {
            self.tab_to_cell(false, window, cx);
            return;
        }
        self.change_level(false, window, cx);
    }

    // ----- Going from cell to cell -----------------------------------------------

    /// Edits another cell of the table edited, with the caret where
    /// `landing` puts it.
    fn go_to_cell(
        &mut self,
        cell: (usize, usize),
        landing: Landing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, ..)) = self.editing_cell() else {
            return;
        };
        let Some(paragraphs) = self.paragraphs_of(id, Some(cell)) else {
            return;
        };
        let end = text_ops::end(&paragraphs);
        let (anchor, caret) = match landing {
            Landing::All => ((0, 0), end),
            Landing::Start => ((0, 0), (0, 0)),
            Landing::End => (end, end),
            Landing::Near { .. } => ((0, 0), (0, 0)),
        };
        self.start_editing_cell(id, cell, anchor, caret, cx);
        if let Landing::Near { x, top } = landing
            && let Some(layout) = self.layout_of(id, Some(cell), window)
        {
            let line = if top { (0, 0) } else { end };
            if let Some(((_, upper), (_, lower))) = layout.caret(line) {
                let spot = text_ops::clamp(&paragraphs, layout.spot_at(x, (upper + lower) / 2.0));
                if let Some(edit) = &mut self.text {
                    edit.anchor = spot;
                    edit.caret = spot;
                }
            }
        }
        cx.notify();
    }

    /// Tab and Shift+Tab in a table: the next or the previous cell, its
    /// text selected. Tab in the last cell adds a row, as PowerPoint does.
    fn tab_to_cell(&mut self, onward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, row, column)) = self.editing_cell() else {
            return;
        };
        let Some(table) = self.shape_on_slide(id).and_then(table_of) else {
            return;
        };
        let cells = table.shown_cells();
        let Some(at) = cells.iter().position(|cell| *cell == (row, column)) else {
            return;
        };
        let next = if onward {
            cells.get(at + 1).copied()
        } else {
            at.checked_sub(1).and_then(|at| cells.get(at).copied())
        };
        match next {
            Some(cell) => self.go_to_cell(cell, Landing::All, window, cx),
            None if onward => {
                let rows = table.rows.len();
                if self.add_table_row(id, window, cx) {
                    self.go_to_cell((rows, 0), Landing::All, window, cx);
                }
            }
            None => {}
        }
    }

    /// Adds a row at the end of a table, like its last one but empty, and
    /// makes the table that much taller.
    fn add_table_row(&mut self, id: ShapeId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(shape) = self.shape_on_slide(id) else {
            return false;
        };
        let Some(table) = table_of(shape) else {
            return false;
        };
        let Some(last) = table.rows.last() else {
            return false;
        };
        let covered = table.covered();
        let last_covered = covered.last().cloned().unwrap_or_default();
        let empty = |cell: &kernova_slides::TableCell, keep_span: bool| {
            let mut cell = cell.clone();
            let first = cell.text.paragraphs.first().cloned().unwrap_or_default();
            cell.text.paragraphs = vec![TextParagraph {
                runs: Vec::new(),
                ..first
            }];
            cell.row_span = 1;
            if !keep_span {
                cell.column_span = 1;
            }
            cell
        };
        let spanned = kernova_slides::TableRow {
            height: last.height,
            cells: last
                .cells
                .iter()
                .zip(&last_covered)
                .map(|(cell, covered)| empty(cell, !covered))
                .collect(),
        };
        let plain = kernova_slides::TableRow {
            height: last.height,
            cells: last.cells.iter().map(|cell| empty(cell, false)).collect(),
        };
        let mut frame = shape.frame;
        frame.height += last.height.max(0);
        let added = |row: kernova_slides::TableRow| {
            move |shape: &mut Shape| {
                if let ShapeKind::Table(table) = &mut shape.kind {
                    table.rows.push(row);
                }
                shape.frame = frame;
            }
        };
        let done = self.edit(EditKind::Other, window, cx, |tx| {
            tx.update_shape(id, added(spanned))
                .or_else(|_| tx.update_shape(id, added(plain)))
        });
        match done {
            Ok(()) => {
                // The new row's text may make it taller than its height.
                if let Some(heights) =
                    table_heights(&self.presentation, self.current, id, &self.fonts, window)
                {
                    let wanted = (heights.iter().sum::<f32>() * 12_700.0).round() as i64;
                    if (wanted - frame.height).abs() > 6_350 {
                        let fitted = kernova_slides::Frame {
                            height: wanted.max(12_700),
                            ..frame
                        };
                        let _ =
                            self.edit(EditKind::Other, window, cx, |tx| tx.set_frame(id, fitted));
                        self.last_edit = None;
                    }
                }
                true
            }
            Err(error) => {
                self.notify(super::Toast::error(error.to_string()), window, cx);
                false
            }
        }
    }

    /// The cell beside the one edited: before or after it in the table's
    /// order, or above or below it.
    fn cell_beside(&self, way: Way) -> Option<(usize, usize)> {
        let (id, row, column) = self.editing_cell()?;
        let table = self.shape_on_slide(id).and_then(table_of)?;
        let cell = table.cell(row, column)?;
        match way {
            Way::Before | Way::After => {
                let cells = table.shown_cells();
                let at = cells.iter().position(|each| *each == (row, column))?;
                if way == Way::After {
                    cells.get(at + 1).copied()
                } else {
                    cells.get(at.checked_sub(1)?).copied()
                }
            }
            Way::Up => Some(table.owner(row.checked_sub(1)?, column)),
            Way::Down => {
                let below = row + cell.row_span.max(1) as usize;
                (below < table.rows.len()).then(|| table.owner(below, column))
            }
        }
    }

    // ----- Moving ------------------------------------------------------------------

    fn move_caret(
        &mut self,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        to: impl FnOnce(&[TextParagraph], Option<&ShapeText>, &TextEdit) -> (Spot, Option<f32>),
    ) {
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        let layout = self.edited_layout(window);
        let Some(edit) = &mut self.text else {
            return;
        };
        let (spot, goal) = to(&paragraphs, layout.as_ref(), edit);
        edit.caret = text_ops::clamp(&paragraphs, spot);
        if !extend {
            edit.anchor = edit.caret;
        }
        edit.goal = goal;
        edit.pending = None;
        edit.marked = None;
        cx.notify();
    }

    fn step(&mut self, onward: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        // At the start or end of a cell's text, an arrow goes on into the
        // cell before or after.
        if !extend
            && let (Some(edit), Some(paragraphs)) = (&self.text, self.edited_paragraphs())
            && edit.cell.is_some()
            && edit.collapsed()
        {
            let at_edge = if onward {
                edit.caret == text_ops::end(&paragraphs)
            } else {
                edit.caret == (0, 0)
            };
            let way = if onward { Way::After } else { Way::Before };
            if at_edge && let Some(cell) = self.cell_beside(way) {
                let landing = if onward { Landing::Start } else { Landing::End };
                self.go_to_cell(cell, landing, window, cx);
                return;
            }
        }
        self.move_caret(extend, window, cx, |paragraphs, _, edit| {
            let (from, to) = edit.selection();
            let spot = match (onward, extend || edit.collapsed()) {
                // An arrow without Shift lets go of a selection at its end.
                (true, false) => to,
                (false, false) => from,
                (true, true) => text_ops::after(paragraphs, edit.caret),
                (false, true) => text_ops::before(paragraphs, edit.caret),
            };
            (spot, None)
        });
    }

    fn line_step(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        // On the first or last line of a cell, up and down go on into the
        // cell above or below, near where the caret was across.
        if !extend
            && let Some(edit) = &self.text
            && edit.cell.is_some()
            && let Some(layout) = self.edited_layout(window)
            && layout.vertical(edit.caret, edit.goal, down).is_none()
        {
            let x = layout.caret(edit.caret).map(|((x, _), _)| x);
            let way = if down { Way::Down } else { Way::Up };
            if let (Some(x), Some(cell)) = (x, self.cell_beside(way)) {
                self.go_to_cell(cell, Landing::Near { x, top: down }, window, cx);
                return;
            }
        }
        self.move_caret(extend, window, cx, |paragraphs, layout, edit| {
            let Some(layout) = layout else {
                return (edit.caret, None);
            };
            match layout.vertical(edit.caret, edit.goal, down) {
                Some((spot, x)) => (spot, Some(x)),
                None if down => (text_ops::end(paragraphs), None),
                None => ((0, 0), None),
            }
        });
    }

    fn line_end(&mut self, end: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.move_caret(extend, window, cx, |_, layout, edit| {
            let Some(layout) = layout else {
                return (edit.caret, None);
            };
            let (start, finish) = layout.line_ends(edit.caret);
            (if end { finish } else { start }, None)
        });
    }

    pub(super) fn text_left(&mut self, _: &TextLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.step(false, false, window, cx);
    }

    pub(super) fn text_right(
        &mut self,
        _: &TextRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step(true, false, window, cx);
    }

    pub(super) fn text_select_left(
        &mut self,
        _: &TextSelectLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step(false, true, window, cx);
    }

    pub(super) fn text_select_right(
        &mut self,
        _: &TextSelectRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step(true, true, window, cx);
    }

    pub(super) fn text_up(&mut self, _: &TextUp, window: &mut Window, cx: &mut Context<Self>) {
        self.line_step(false, false, window, cx);
    }

    pub(super) fn text_down(&mut self, _: &TextDown, window: &mut Window, cx: &mut Context<Self>) {
        self.line_step(true, false, window, cx);
    }

    pub(super) fn text_select_up(
        &mut self,
        _: &TextSelectUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_step(false, true, window, cx);
    }

    pub(super) fn text_select_down(
        &mut self,
        _: &TextSelectDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_step(true, true, window, cx);
    }

    pub(super) fn text_home(&mut self, _: &TextHome, window: &mut Window, cx: &mut Context<Self>) {
        self.line_end(false, false, window, cx);
    }

    pub(super) fn text_end(&mut self, _: &TextEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.line_end(true, false, window, cx);
    }

    pub(super) fn text_select_home(
        &mut self,
        _: &TextSelectHome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_end(false, true, window, cx);
    }

    pub(super) fn text_select_end(
        &mut self,
        _: &TextSelectEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_end(true, true, window, cx);
    }

    pub(super) fn text_start(
        &mut self,
        _: &TextStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_caret(false, window, cx, |_, _, _| ((0, 0), None));
    }

    pub(super) fn text_finish(
        &mut self,
        _: &TextFinish,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_caret(false, window, cx, |paragraphs, _, _| {
            (text_ops::end(paragraphs), None)
        });
    }

    pub(super) fn text_select_all(
        &mut self,
        _: &TextSelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        if let Some(edit) = &mut self.text {
            edit.anchor = (0, 0);
            edit.caret = text_ops::end(&paragraphs);
            cx.notify();
        }
    }

    pub(super) fn edit_text(&mut self, _: &EditText, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_shapes();
        let [id] = selected.as_slice() else {
            return;
        };
        let Some(slide) = self.presentation.slides().get(self.current) else {
            return;
        };
        let Some(shape) = slide.shape(*id) else {
            return;
        };
        if !has_text(shape) {
            return;
        }
        let id = *id;
        let end = self
            .paragraphs_of(id, table_of(shape).map(|_| (0, 0)))
            .map(|paragraphs| text_ops::end(&paragraphs))
            .unwrap_or_default();
        self.start_editing(id, (0, 0), end, cx);
    }

    /// The one table selected while no text is edited, whose first cell
    /// what is typed goes into.
    pub(super) fn typing_table(&self) -> Option<ShapeId> {
        if self.is_editing() {
            return None;
        }
        let selected = self.selected_shapes();
        let [id] = selected.as_slice() else {
            return None;
        };
        self.shape_on_slide(*id).and_then(table_of).map(|_| *id)
    }

    /// Whether typing has text to go into: the text edited, or the first
    /// cell of the table selected, which it starts editing at the end.
    fn begin_typing(&mut self, cx: &mut Context<Self>) -> bool {
        if self.is_editing() {
            return true;
        }
        let Some(id) = self.typing_table() else {
            return false;
        };
        let end = self
            .paragraphs_of(id, Some((0, 0)))
            .map(|paragraphs| text_ops::end(&paragraphs))
            .unwrap_or_default();
        self.start_editing_cell(id, (0, 0), end, end, cx);
        self.is_editing()
    }

    pub(super) fn stop_editing_text(
        &mut self,
        _: &StopEditing,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
    }

    // ----- The clipboard -----------------------------------------------------------

    pub(super) fn selected_text(&self) -> Option<String> {
        let edit = self.text.as_ref()?;
        if edit.collapsed() {
            return None;
        }
        let paragraphs = self.edited_paragraphs()?;
        let (from, to) = edit.selection();
        Some(text_ops::text_between(&paragraphs, from, to))
    }

    pub(super) fn text_copy(&mut self, _: &TextCopy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn text_cut(&mut self, _: &TextCut, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.delete_selection_or(false, window, cx);
        }
    }

    pub(super) fn text_paste(
        &mut self,
        _: &TextPaste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let pasted = pasted.replace("\r\n", "\n");
        self.type_text(&pasted, window, cx);
        // A paste is a step of its own.
        self.last_edit = None;
    }

    // ----- Formatting --------------------------------------------------------------

    /// The formatting of the text selected, or at the caret, or of the
    /// first selected shape's first run; and the paragraph there.
    pub(super) fn current_format(&self) -> (RunFormat, Vec<RunFormat>, TextParagraph) {
        if let (Some(edit), Some(paragraphs)) = (&self.text, self.edited_paragraphs()) {
            let (from, to) = edit.selection();
            let formats = match &edit.pending {
                Some(pending) if edit.collapsed() => vec![pending.clone()],
                _ => text_ops::formats_between(&paragraphs, from, to),
            };
            let paragraph = paragraphs.get(edit.caret.0).cloned().unwrap_or_default();
            return (formats[0].clone(), formats, paragraph);
        }
        let slide = self.presentation.slides().get(self.current);
        let shapes: Vec<&Shape> = self
            .selected_shapes()
            .iter()
            .filter_map(|id| slide.and_then(|slide| slide.shape(*id)))
            .collect();
        let formats: Vec<RunFormat> = shapes
            .iter()
            .flat_map(|shape| shape.text_bodies())
            .flat_map(|text| text.runs().map(|run| run.format.clone()))
            .collect();
        let paragraph = shapes
            .first()
            .and_then(|shape| shape.text_bodies().into_iter().next())
            .and_then(|text| text.paragraphs.first().cloned())
            .unwrap_or_default();
        let formats = if formats.is_empty() {
            vec![RunFormat::default()]
        } else {
            formats
        };
        (formats[0].clone(), formats, paragraph)
    }

    /// The shape the formatting shown is for: the one edited, or the first
    /// selected.
    pub(super) fn formatted_shape(&self) -> Option<ShapeId> {
        self.editing_shape()
            .or_else(|| self.selected_shapes().first().copied())
    }

    /// Whether there is text to format: being edited, or in a selected
    /// shape.
    pub(super) fn can_format(&self) -> bool {
        if self.is_editing() {
            return true;
        }
        let Some(slide) = self.presentation.slides().get(self.current) else {
            return false;
        };
        self.selected_shapes()
            .iter()
            .filter_map(|id| slide.shape(*id))
            .any(has_text)
    }

    /// Changes run formatting: of the text selected; of what is typed next
    /// when only the caret is there; of all the text of the selected shapes
    /// when none is edited.
    pub(super) fn format_runs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut RunFormat) + Clone,
    ) {
        if self.is_editing() {
            let collapsed = self.text.as_ref().is_some_and(TextEdit::collapsed);
            if collapsed {
                let paragraphs = self.edited_paragraphs().unwrap_or_default();
                if let Some(edit) = &mut self.text {
                    let mut format = edit
                        .pending
                        .clone()
                        .unwrap_or_else(|| text_ops::format_at(&paragraphs, edit.caret));
                    change(&mut format);
                    edit.pending = Some(format);
                }
                cx.notify();
                return;
            }
            self.change_text(false, window, cx, move |paragraphs, edit| {
                let (from, to) = edit.selection();
                text_ops::format_between(paragraphs, from, to, change);
            });
            return;
        }
        let slide = self.presentation.slides().get(self.current);
        let ids: Vec<ShapeId> = self
            .selected_shapes()
            .into_iter()
            .filter(|id| {
                slide
                    .and_then(|slide| slide.shape(*id))
                    .is_some_and(has_text)
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        self.try_edit(window, cx, |tx| {
            for id in &ids {
                // An empty shape's text takes it too, for what is typed
                // in it later: its first paragraph gets an empty run's
                // worth of nothing, so it goes on the paragraphs' runs.
                tx.format_text(*id, change.clone())?;
            }
            Ok(())
        });
    }

    /// Changes paragraph formatting: of the paragraphs the selection or the
    /// caret touches, or of all the paragraphs of the selected shapes.
    pub(super) fn format_paragraphs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut TextParagraph) + Clone,
    ) {
        if self.is_editing() {
            self.change_text(false, window, cx, move |paragraphs, edit| {
                let (from, to) = edit.selection();
                for index in text_ops::paragraphs_between(from, to) {
                    if let Some(paragraph) = paragraphs.get_mut(index) {
                        change(paragraph);
                    }
                }
            });
            return;
        }
        let slide = self.presentation.slides().get(self.current);
        let ids: Vec<ShapeId> = self
            .selected_shapes()
            .into_iter()
            .filter(|id| {
                slide
                    .and_then(|slide| slide.shape(*id))
                    .is_some_and(has_text)
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        self.try_edit(window, cx, |tx| {
            for id in &ids {
                tx.format_paragraphs(*id, change.clone())?;
            }
            Ok(())
        });
    }

    /// Sets where the text of the edited or selected shapes sits in them,
    /// as 对齐文本 does.
    pub(super) fn set_anchor(
        &mut self,
        anchor: VerticalAnchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<ShapeId> = match self.editing_shape() {
            Some(id) => vec![id],
            None => self.selected_shapes(),
        };
        let slide = self.presentation.slides().get(self.current);
        let ids: Vec<ShapeId> = ids
            .into_iter()
            .filter(|id| slide.and_then(|s| s.shape(*id)).is_some_and(has_text))
            .collect();
        if ids.is_empty() {
            return;
        }
        // In a table, the cell edited, or all its cells.
        let cell = self.editing_cell().map(|(_, row, column)| (row, column));
        self.try_edit(window, cx, |tx| {
            for id in &ids {
                tx.update_shape(*id, |shape| match &mut shape.kind {
                    ShapeKind::Table(table) => {
                        for (r, row) in table.rows.iter_mut().enumerate() {
                            for (c, each) in row.cells.iter_mut().enumerate() {
                                if cell.is_none_or(|cell| cell == (r, c)) {
                                    each.text.anchor = Some(anchor);
                                }
                            }
                        }
                    }
                    _ => {
                        if let Some(text) = shape.text_mut() {
                            text.anchor = Some(anchor);
                        }
                    }
                })?;
            }
            Ok(())
        });
    }

    /// Toggles a run property: on unless all the text has it on.
    fn toggle(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        get: fn(&RunFormat) -> Option<bool>,
        set: fn(&mut RunFormat, bool),
        inherited: bool,
    ) {
        let (_, formats, _) = self.current_format();
        let all_on = formats
            .iter()
            .all(|format| get(format).unwrap_or(inherited));
        self.format_runs(window, cx, move |format| set(format, !all_on));
    }

    /// How the formatted text shows where its runs leave things unset, at
    /// a paragraph's `level`: from the master, or for a table's cells from
    /// its style (whose header row is bold).
    fn inherited_style(&self, level: u8) -> Option<kernova_editor::text_box::BoxStyle> {
        self.formatted_defaults(level, &RunFormat::default())
            .map(|(style, _, _)| style)
    }

    /// How text in `format` shows in the formatted shape at `level`, with
    /// the alignment and anchor its paragraphs and box leave unset get:
    /// in a table's cell, as its style and its own anchor say.
    pub(super) fn formatted_defaults(
        &self,
        level: u8,
        format: &RunFormat,
    ) -> Option<(
        kernova_editor::text_box::BoxStyle,
        Alignment,
        VerticalAnchor,
    )> {
        let id = self.formatted_shape()?;
        let shape = self.shape_on_slide(id)?;
        if let Some(table) = table_of(shape) {
            let (row, column) = self
                .editing_cell()
                .map_or((0, 0), |(_, row, column)| (row, column));
            let style = kernova_editor::slide_view::cell_defaults(
                &self.presentation,
                self.current,
                id,
                row,
                format,
            )?;
            let anchor = table
                .cell(row, column)
                .and_then(|cell| cell.text.anchor)
                .unwrap_or(VerticalAnchor::Top);
            return Some((style, Alignment::Left, anchor));
        }
        kernova_editor::slide_view::shape_defaults(
            &self.presentation,
            self.current,
            id,
            level,
            format,
        )
    }

    fn inherited_bold(&self) -> bool {
        self.inherited_style(0).is_some_and(|style| style.bold)
    }

    pub(super) fn toggle_bold(
        &mut self,
        _: &ToggleBold,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inherited = self.inherited_bold();
        self.toggle(window, cx, |f| f.bold, |f, on| f.bold = Some(on), inherited);
    }

    pub(super) fn toggle_italic(
        &mut self,
        _: &ToggleItalic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle(window, cx, |f| f.italic, |f, on| f.italic = Some(on), false);
    }

    pub(super) fn toggle_underline(
        &mut self,
        _: &ToggleUnderline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle(
            window,
            cx,
            |f| f.underline,
            |f, on| f.underline = Some(on),
            false,
        );
    }

    pub(super) fn toggle_strike(
        &mut self,
        _: &ToggleStrike,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle(window, cx, |f| f.strike, |f, on| f.strike = Some(on), false);
    }

    /// The size the master gives the shape's text at `level`.
    fn default_size(&self, level: u8) -> f32 {
        self.inherited_style(level).map_or(18.0, |style| style.size)
    }

    /// 增大字号 and 减小字号: each size a step along PowerPoint's list.
    fn step_font(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.default_size(0);
        self.format_runs(window, cx, move |format| {
            let now = format.size.unwrap_or(size);
            format.size = Some(step_size(now, up));
        });
    }

    pub(super) fn grow_font(&mut self, _: &GrowFont, window: &mut Window, cx: &mut Context<Self>) {
        self.step_font(true, window, cx);
    }

    pub(super) fn shrink_font(
        &mut self,
        _: &ShrinkFont,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_font(false, window, cx);
    }

    pub(super) fn set_alignment(
        &mut self,
        alignment: Alignment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format_paragraphs(window, cx, move |paragraph| {
            paragraph.alignment = Some(alignment)
        });
    }

    pub(super) fn align_left(
        &mut self,
        _: &AlignLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_alignment(Alignment::Left, window, cx);
    }

    pub(super) fn align_centre(
        &mut self,
        _: &AlignCentre,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_alignment(Alignment::Center, window, cx);
    }

    pub(super) fn align_right(
        &mut self,
        _: &AlignRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_alignment(Alignment::Right, window, cx);
    }

    pub(super) fn justify(&mut self, _: &Justify, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Justify, window, cx);
    }

    /// 清除所有格式: the text back to what the master gives it.
    pub(super) fn clear_formatting(
        &mut self,
        _: &ClearFormatting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format_runs(window, cx, |format| {
            let link = format.link.take();
            *format = RunFormat {
                link,
                ..RunFormat::default()
            };
        });
    }

    /// 项目符号 and 编号: on for the paragraphs, or off again when they all
    /// have it.
    pub(super) fn toggle_bullets(
        &mut self,
        numbered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, _, paragraph) = self.current_format();
        let has = matches!(
            (&paragraph.bullet, numbered),
            (Some(Bullet::Char { .. }), false) | (Some(Bullet::Numbered { .. }), true)
        );
        let bullet = match (has, numbered) {
            (true, _) => Bullet::None,
            (false, false) => Bullet::dot(),
            (false, true) => Bullet::Numbered {
                scheme: "arabicPeriod".into(),
                start: 1,
            },
        };
        self.format_paragraphs(window, cx, move |paragraph| {
            paragraph.bullet = Some(bullet.clone())
        });
    }

    pub(super) fn set_line_spacing(
        &mut self,
        lines: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format_paragraphs(window, cx, move |paragraph| {
            paragraph.line_spacing = Some(Spacing::Lines(lines))
        });
    }

    pub(super) fn shift_level(
        &mut self,
        deeper: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format_paragraphs(window, cx, move |paragraph| {
            paragraph.level = if deeper {
                (paragraph.level + 1).min(MAX_LEVEL)
            } else {
                paragraph.level.saturating_sub(1)
            };
        });
    }
}

/// PowerPoint's list of font sizes.
pub(super) const SIZES: [f32; 20] = [
    8., 9., 10., 10.5, 11., 12., 14., 16., 18., 20., 24., 28., 32., 36., 40., 44., 48., 54., 60.,
    66.,
];

/// The next size up or down PowerPoint's list, from any size.
pub(super) fn step_size(points: f32, up: bool) -> f32 {
    let more = [72., 80., 88., 96.];
    let all: Vec<f32> = SIZES.iter().chain(more.iter()).copied().collect();
    if up {
        all.iter()
            .copied()
            .find(|size| *size > points + 0.01)
            .unwrap_or_else(|| (points / 10.).floor() * 10. + 10.)
    } else {
        all.iter()
            .rev()
            .copied()
            .find(|size| *size < points - 0.01)
            .unwrap_or(1f32.max(points - 1.))
    }
}

impl EntityInputHandler for PresentationWindow {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let edit = self.text.as_ref()?;
        let text = self.edited_paragraphs()?.get(edit.caret.0)?.text();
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
        let edit = self.text.as_ref()?;
        let text = self.edited_paragraphs()?.get(edit.caret.0)?.text();
        let caret = byte_to_utf16(&text, edit.caret.1);
        if edit.anchor.0 != edit.caret.0 {
            return Some(UTF16Selection {
                range: caret..caret,
                reversed: false,
            });
        }
        let anchor = byte_to_utf16(&text, edit.anchor.1);
        Some(UTF16Selection {
            range: anchor.min(caret)..anchor.max(caret),
            reversed: caret < anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let edit = self.text.as_ref()?;
        let (start, end) = edit.marked?;
        if start.0 != edit.caret.0 {
            return None;
        }
        let text = self.edited_paragraphs()?.get(start.0)?.text();
        Some(byte_to_utf16(&text, start.1)..byte_to_utf16(&text, end.1))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.text {
            edit.marked = None;
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.begin_typing(cx) {
            return;
        }
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        let Some(edit) = &mut self.text else {
            return;
        };
        if let Some((start, end)) = edit.marked.take() {
            edit.anchor = start;
            edit.caret = end;
        } else if let Some(range) = range_utf16 {
            let text = paragraphs
                .get(edit.caret.0)
                .map(TextParagraph::text)
                .unwrap_or_default();
            edit.anchor = (edit.caret.0, utf16_to_byte(&text, range.start));
            edit.caret = (edit.caret.0, utf16_to_byte(&text, range.end));
        }
        if typed.is_empty() {
            self.delete_selection_or(false, window, cx);
            return;
        }
        self.type_text(typed, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.begin_typing(cx) {
            return;
        }
        let Some(paragraphs) = self.edited_paragraphs() else {
            return;
        };
        let Some(edit) = &mut self.text else {
            return;
        };
        if let Some((start, end)) = edit.marked.take() {
            edit.anchor = start;
            edit.caret = end;
        } else if let Some(range) = range_utf16 {
            let text = paragraphs
                .get(edit.caret.0)
                .map(TextParagraph::text)
                .unwrap_or_default();
            edit.anchor = (edit.caret.0, utf16_to_byte(&text, range.start));
            edit.caret = (edit.caret.0, utf16_to_byte(&text, range.end));
        }
        let start = edit.selection().0;
        let pending = edit.pending.clone();
        let first = self.first_typing();
        self.change_text(true, window, cx, |paragraphs, edit| {
            let (from, to) = edit.selection();
            let empty = paragraphs.iter().all(|paragraph| paragraph.runs.is_empty());
            let format = pending.unwrap_or_else(|| {
                if empty {
                    first
                } else {
                    text_ops::format_at(paragraphs, from)
                }
            });
            let at = text_ops::delete(paragraphs, from, to);
            let end = text_ops::insert(paragraphs, at, new_text, &format);
            edit.marked = (!new_text.is_empty()).then_some((at, end));
            let caret = match new_selected_range {
                Some(range) => (at.0, at.1 + utf16_to_byte(new_text, range.end)),
                None => end,
            };
            edit.caret = caret;
            edit.anchor = caret;
        });
        let _ = start;
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let edit = self.text.as_ref()?;
        let text = self.edited_paragraphs()?.get(edit.caret.0)?.text();
        let spot = (edit.caret.0, utf16_to_byte(&text, range_utf16.start));
        let layout = self.edited_layout(window)?;
        let ((x, y), (_, bottom)) = layout.caret(spot)?;
        let bounds = self.objects.bounds.get();
        let (width, _) = kernova_editor::slide_view::slide_points(&self.presentation);
        let scale = f32::from(bounds.size.width) / width.max(1.0);
        Some(Bounds::new(
            bounds.origin + point(px(x * scale), px(y * scale)),
            size(px(2.0), px(((bottom - y) * scale).max(1.0))),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let edit = self.text.as_ref()?;
        let bounds = self.objects.bounds.get();
        let (width, _) = kernova_editor::slide_view::slide_points(&self.presentation);
        let scale = f32::from(bounds.size.width) / width.max(1.0);
        let layout = self.edited_layout(window)?;
        let x = f32::from(at.x - bounds.origin.x) / scale;
        let y = f32::from(at.y - bounds.origin.y) / scale;
        let spot = layout.spot_at(x, y);
        if spot.0 != edit.caret.0 {
            return None;
        }
        let text = self.edited_paragraphs()?.get(spot.0)?.text();
        Some(byte_to_utf16(&text, spot.1))
    }
}

// ----- Links ---------------------------------------------------------------------

impl PresentationWindow {
    /// What 插入链接 starts from: the text selected, when it is in one
    /// paragraph, and the link there. Without text edited, the selected
    /// shapes' link, and no text, as their text is linked as it is.
    pub(super) fn link_draft(&self) -> (Option<String>, Option<String>) {
        if let (Some(edit), Some(paragraphs)) = (&self.text, self.edited_paragraphs()) {
            let (from, to) = edit.selection();
            let link = text_ops::formats_between(&paragraphs, from, to)
                .into_iter()
                .find_map(|format| format.link);
            let text = (from.0 == to.0).then(|| text_ops::text_between(&paragraphs, from, to));
            return (text, link);
        }
        let (_, formats, _) = self.current_format();
        (None, formats.into_iter().find_map(|format| format.link))
    }

    /// Links the text selected to `address`, showing `text` in its place
    /// when that is given and different; at the caret, puts in `text`
    /// linked. `None` takes the link away. Without text edited, links all
    /// the text of the selected shapes.
    pub(super) fn set_text_link(
        &mut self,
        text: Option<String>,
        address: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_editing() {
            self.format_runs(window, cx, move |format| format.link = address.clone());
            return;
        }
        self.change_text(false, window, cx, move |paragraphs, edit| {
            let (from, to) = edit.selection();
            let shown = text_ops::text_between(paragraphs, from, to);
            let typed = text
                .filter(|text| !text.is_empty() && *text != shown)
                .or_else(|| (from == to).then(|| address.clone()).flatten());
            match typed {
                Some(typed) => {
                    let mut format = text_ops::format_at(paragraphs, from);
                    format.link = address.clone();
                    let at = text_ops::delete(paragraphs, from, to);
                    let end = text_ops::insert(paragraphs, at, &typed, &format);
                    edit.anchor = at;
                    edit.caret = end;
                }
                None => {
                    text_ops::format_between(paragraphs, from, to, |format| {
                        format.link = address.clone()
                    });
                }
            }
        });
    }
}
