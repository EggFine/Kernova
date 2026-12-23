//! What the grid shows of a workbook: the cells of its active sheet with
//! their looks, read from `kernova_sheet`, and every change the grid asks
//! for made through `Workbook::edit`, so that it can be undone.

use crate::file_window::By;
use gpui_kit::*;
use kernova_sheet::{
    BorderKind, BorderLine, CellContent, CellRange, CellRef, CellStyle, Color, EditError, HAlign,
    History, Origin, PasteOptions, PasteWhat, RequestId, RequestState, Revision, Sheet, SheetId,
    SheetSetting, Step, Transaction, Tx, VAlign, Value, Workbook,
};
use neo_ui::grid::{
    AxisSizes, BorderStroke, BorderStyle, CellAlign, CellBorders, CellCommit, CellKind, CellLook,
    CellVAlign, CellView, DataGrid, FormulaReference, GridCell, GridDelegate, GridRange,
    GridSelection, tsv,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The most cells one copy, paste, fill or Ctrl+Enter takes, so that a
/// whole column selected does not stall the window.
pub(super) const MOST_CELLS: u64 = 200_000;

/// The undo limit, as `History::default`'s.
const UNDO_LIMIT: usize = 1000;

/// The grid's delegate: the workbook, its history, and the sheet shown.
pub(crate) struct SheetGrid {
    pub(super) workbook: Workbook,
    history: History,
    /// The sheet the grid shows.
    pub(super) sheet: SheetId,
    /// Each style's look, by `StyleId`; `None` for the default style.
    looks: Vec<Option<Arc<CellLook>>>,
    /// The state of the workbook last saved, as the history names it;
    /// `None` when none of its states was, as for a recovered copy.
    saved: Option<Revision>,
    /// Each sheet's zoom in percent, where it was changed since the
    /// workbook opened. As in Excel, zooming is no edit: it is not undone,
    /// and goes into the file when it is saved.
    zooms: HashMap<SheetId, u16>,
    /// 显示公式 (Ctrl+`): the cells show their formulas.
    pub(super) show_formulas: bool,
    /// What was last copied or cut here; a cut is let go of once it is
    /// pasted.
    pub(super) copied: Option<Copied>,
    /// The cells the last paste put down, for the window to select them.
    pub(super) pasted: Option<CellRange>,
    /// Why the last paste the grid asked for could not be made, for the
    /// window to say.
    pub(super) problem: Option<String>,
    /// Set by a paste of what lies over cells, or of a picture, for the
    /// window to put it over the sheet.
    pub(super) objects_pasted: bool,
    /// Set by a change the grid did not make itself (paste, clear), for the
    /// window to refresh it.
    pub(super) changed: bool,
    /// How often anything has changed, for what is kept of its looks.
    changes: u64,
    functions: Vec<SharedString>,
}

impl SheetGrid {
    pub(crate) fn new(workbook: Workbook) -> Self {
        let sheet = shown_sheet(&workbook, workbook.active());
        let history = History::new(UNDO_LIMIT);
        let saved = Some(history.revision());
        let mut grid = SheetGrid {
            workbook,
            history,
            sheet,
            looks: Vec::new(),
            saved,
            zooms: HashMap::new(),
            show_formulas: false,
            copied: None,
            pasted: None,
            problem: None,
            objects_pasted: false,
            changed: false,
            changes: 0,
            functions: Vec::new(),
        };
        grid.rebuild_looks();
        grid.rebuild_completions();
        grid
    }

    pub(super) fn current_sheet(&self) -> &Sheet {
        self.workbook
            .sheet(self.sheet)
            .unwrap_or(&self.workbook.sheets()[0])
    }

    /// Makes an edit as the user, recording it for undo. A failed edit
    /// changes nothing.
    pub(super) fn edit<T>(
        &mut self,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let (value, transaction) = self.workbook.edit(Origin::User, f)?;
        if !transaction.is_empty() {
            self.history.record(transaction);
            self.after_change();
        }
        Ok(value)
    }

    /// Makes an edit for the assistant or an AI tool, and gives the sheet it
    /// asks to have shown, if it does.
    pub(super) fn edit_by<T>(
        &mut self,
        by: By,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Option<SheetId>), EditError> {
        // Going to another sheet is no edit, so the workbook may still name
        // another as the one shown.
        let shown = self.sheet;
        let mut behind = false;
        let (value, transaction) = self.workbook.edit(by.origin(), |tx| {
            behind = tx.workbook().active() != shown;
            if behind {
                tx.set_active(shown)?;
            }
            f(tx)
        })?;
        if transaction.steps.len() <= usize::from(behind) {
            // Nothing but that. Neither is worth a step to undo.
            let _ = self.workbook.apply(&transaction.inverted());
            return Ok((value, None));
        }
        self.let_go_of_zooms(&transaction);
        match by {
            By::Assistant(request) => self.history.record_for(request, transaction),
            By::Agent(_) => self.history.record(transaction),
        }
        self.after_change();
        let active = self.workbook.active();
        Ok((value, (active != self.sheet).then_some(active)))
    }

    /// A zoom an edit sets goes over the one the user left the sheet at.
    fn let_go_of_zooms(&mut self, transaction: &Transaction) {
        for step in &transaction.steps {
            if let Step::Set {
                sheet,
                new: SheetSetting::Zoom(_),
                ..
            } = step
            {
                self.zooms.remove(sheet);
            }
        }
    }

    pub(super) fn request_state(&self, request: RequestId) -> RequestState {
        self.history.request_state(request)
    }

    /// Takes back what was edited for a request, if it can; whether it did.
    pub(super) fn take_back(&mut self, request: RequestId) -> bool {
        match self.history.take_back(request, &mut self.workbook) {
            Ok(Some(_)) => {
                self.after_change();
                true
            }
            _ => false,
        }
    }

    /// Who made the edit that would be undone next.
    pub(super) fn undo_origin(&self) -> Option<Origin> {
        self.history.undo_origin()
    }

    pub(super) fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub(super) fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Undoes the last edit; whether there was one.
    pub(super) fn undo(&mut self) -> bool {
        match self.history.undo(&mut self.workbook) {
            Ok(Some(_)) => {
                self.after_change();
                true
            }
            _ => false,
        }
    }

    /// Redoes the edit last undone; whether there was one.
    pub(super) fn redo(&mut self) -> bool {
        match self.history.redo(&mut self.workbook) {
            Ok(Some(_)) => {
                self.after_change();
                true
            }
            _ => false,
        }
    }

    pub(super) fn is_modified(&self) -> bool {
        self.saved != Some(self.revision())
    }

    /// Notes that the workbook was saved as it was at `revision`.
    pub(super) fn mark_saved(&mut self, revision: Revision) {
        self.saved = Some(revision);
    }

    /// Marks the workbook unsaved, as a recovered one is, until it is
    /// saved.
    pub(super) fn mark_modified(&mut self) {
        self.saved = None;
    }

    /// Which state the workbook is in. Undoing back to a state gives the
    /// same again.
    pub(super) fn revision(&self) -> Revision {
        self.history.revision()
    }

    /// After any change: the looks again if the styles changed, and the
    /// sheet shown kept to one the workbook still has.
    fn after_change(&mut self) {
        if self.looks.len() != self.workbook.styles().len() {
            self.rebuild_looks();
        }
        self.rebuild_completions();
        if self
            .workbook
            .sheet(self.sheet)
            .is_none_or(|sheet| sheet.hidden())
        {
            self.sheet = shown_sheet(&self.workbook, self.workbook.active());
        }
        self.changed = true;
        self.changes += 1;
    }

    /// Another number after every change: values that change by themselves,
    /// such as `NOW()`, do so when anything is edited.
    pub(super) fn changes(&self) -> u64 {
        self.changes
    }

    /// What a formula being typed may complete to: the functions, then
    /// the defined names.
    fn rebuild_completions(&mut self) {
        let functions = kernova_sheet::formula::FUNCTIONS.iter().copied();
        let names = self.workbook.names().map(|defined| defined.name.as_str());
        let completions: Vec<SharedString> = functions
            .chain(names)
            .map(SharedString::from)
            .collect::<Vec<_>>();
        if completions != self.functions {
            self.functions = completions;
        }
    }

    fn rebuild_looks(&mut self) {
        self.looks = self
            .workbook
            .styles()
            .iter()
            .map(|style| (!style.is_default()).then(|| Arc::new(look_of(style))))
            .collect();
    }

    /// The workbook to save: as it is, with the sheet shown as the one that
    /// opens, as Excel saves it.
    pub(super) fn workbook_to_save(&self) -> Workbook {
        let mut workbook = self.workbook.clone();
        let active = (workbook.active() != self.sheet).then_some(self.sheet);
        let _ = workbook.edit(Origin::User, |tx| {
            if let Some(sheet) = active {
                tx.set_active(sheet)?;
            }
            for (sheet, zoom) in &self.zooms {
                if tx.workbook().sheet(*sheet).is_some() {
                    tx.set_sheet_zoom(*sheet, Some(*zoom))?;
                }
            }
            Ok(())
        });
        workbook
    }

    /// The zoom the sheet shown is at, in percent.
    pub(super) fn zoom(&self) -> u16 {
        self.zooms
            .get(&self.sheet)
            .copied()
            .or(self.current_sheet().props().zoom)
            .unwrap_or(100)
    }

    /// Keeps the sheet shown at `percent`.
    pub(super) fn set_zoom(&mut self, percent: u16) {
        self.zooms.insert(self.sheet, percent);
    }

    /// The rows and columns of the sheet shown, its merges and its frozen
    /// panes, pushed to the grid.
    pub(super) fn push_shape(grid: &mut DataGrid<Self>, cx: &mut Context<DataGrid<Self>>) {
        let sheet = grid.delegate().current_sheet();
        let props = sheet.props();
        let default_row = row_pixels(kernova_sheet::DEFAULT_ROW_HEIGHT);
        // The rows the 筛选 hides, over the heights the rows keep.
        let filtered = props.filter.iter().flat_map(|filter| filter.hidden.iter());
        let rows = AxisSizes::uniform(kernova_sheet::MAX_ROWS, default_row).with(
            props
                .rows
                .iter()
                .map(|(row, height)| (*row, row_pixels(*height)))
                .chain(filtered.map(|row| (*row, 0.))),
        );
        let default_col = column_pixels(kernova_sheet::DEFAULT_COLUMN_WIDTH);
        let cols = AxisSizes::uniform(kernova_sheet::MAX_COLS, default_col).with(
            props
                .columns
                .iter()
                .map(|(col, width)| (*col, column_pixels(*width))),
        );
        let merges: Vec<GridRange> = props.merges.iter().map(|range| to_range(*range)).collect();
        let frozen = props.frozen.map_or((0, 0), |at| (at.row, at.col));
        let (gridlines, headings) = (!props.gridlines_hidden, !props.headings_hidden);
        grid.set_rows(rows, cx);
        grid.set_columns(cols, cx);
        grid.set_merges(merges, cx);
        grid.set_frozen(frozen.0, frozen.1, cx);
        grid.set_gridlines(gridlines, cx);
        grid.set_headers(headings, cx);
        let zoom = f32::from(grid.delegate().zoom()) / 100.;
        if (grid.zoom() - zoom).abs() > f32::EPSILON {
            grid.set_zoom(zoom, cx);
        }
    }

    /// The values of `ranges`' cells, for the status bar: how many hold
    /// something, and the sum and count of the numbers.
    pub(super) fn summary(&self, selection: &GridSelection) -> Summary {
        let mut summary = Summary::default();
        for (at, cell) in self.current_sheet().cells() {
            if !selection.contains(to_cell(at)) {
                continue;
            }
            match cell.computed() {
                Value::Empty => {}
                Value::Number(n) => {
                    summary.count += 1;
                    summary.numbers += 1;
                    summary.sum += n;
                }
                _ => summary.count += 1,
            }
        }
        summary
    }

    /// Keeps `rows` of typed text from `start`, in one edit.
    /// Pastes the clipboard's `text` into `target` as `options` asks. What
    /// was copied here pastes as Excel's paste does, with its styles,
    /// formulas and merges, and what was cut moves; other text is typed
    /// into the cells from the top left. Gives the cells pasted.
    pub(super) fn paste_text(
        &mut self,
        text: &str,
        target: GridRange,
        options: PasteOptions,
    ) -> Result<Option<CellRange>, EditError> {
        let sheet = self.sheet;
        let target = to_cell_range(target);
        let copied = self
            .copied
            .clone()
            .filter(|copied| copied.text == text && self.workbook.sheet(copied.sheet).is_some());
        match copied {
            // What was cut pastes once, as in Excel.
            Some(copied) if copied.spent => Ok(None),
            Some(copied) if copied.cut => {
                if options != PasteOptions::default() {
                    return Err(EditError::Invalid(
                        "剪切的单元格只能直接粘贴，不能选择性粘贴。",
                    ));
                }
                let moved = CellRange::new(
                    target.start,
                    CellRef::new(
                        target.start.row.saturating_add(copied.range.rows() - 1),
                        target.start.col.saturating_add(copied.range.cols() - 1),
                    ),
                );
                self.edit(|tx| tx.move_range(copied.sheet, copied.range, sheet, target.start))?;
                self.copied = Some(Copied {
                    spent: true,
                    ..copied
                });
                Ok(Some(moved))
            }
            Some(copied) => self
                .edit(|tx| tx.paste(copied.sheet, copied.range, sheet, target, options))
                .map(Some),
            None => {
                if matches!(options.what, PasteWhat::Formats | PasteWhat::ColumnWidths) {
                    return Err(EditError::Invalid(
                        "剪贴板里只有文字，没有格式和列宽可以粘贴。",
                    ));
                }
                let mut rows = tsv::decode(text);
                if options.transpose {
                    rows = transposed(&rows);
                }
                let tall = rows.len().max(1) as u32;
                let wide = rows.iter().map(Vec::len).max().unwrap_or(0).max(1) as u32;
                let skip = options.skip_blanks;
                self.edit(|tx| Self::put_rows(tx, sheet, target.start, &rows, skip))?;
                Ok(Some(CellRange::new(
                    target.start,
                    CellRef::new(
                        (target.start.row + tall - 1).min(kernova_sheet::MAX_ROWS - 1),
                        (target.start.col + wide - 1).min(kernova_sheet::MAX_COLS - 1),
                    ),
                )))
            }
        }
    }

    fn put_rows(
        tx: &mut Tx<'_>,
        sheet: SheetId,
        start: CellRef,
        rows: &[Vec<String>],
        skip_blanks: bool,
    ) -> Result<(), EditError> {
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                let at = CellRef::new(start.row + r as u32, start.col + c as u32);
                if at.is_valid() && !(skip_blanks && text.is_empty()) {
                    tx.set_input(sheet, at, text)?;
                }
            }
        }
        Ok(())
    }
}

/// What was last copied or cut in a window, and the text it put on the
/// clipboard, so that a paste of that text knows it is this copy.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Copied {
    pub(super) sheet: SheetId,
    pub(super) range: CellRange,
    pub(super) cut: bool,
    /// A cut already pasted.
    pub(super) spent: bool,
    text: String,
}

/// Rows of text with rows and columns swapped.
fn transposed(rows: &[Vec<String>]) -> Vec<Vec<String>> {
    let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..wide)
        .map(|c| {
            rows.iter()
                .map(|row| row.get(c).cloned().unwrap_or_default())
                .collect()
        })
        .collect()
}

/// The numbers of the cells selected, as Excel's status bar shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Summary {
    /// Cells holding anything.
    pub count: usize,
    /// Cells holding numbers.
    pub numbers: usize,
    pub sum: f64,
}

/// The sheet to show: `wanted` if it is shown, else the first that is.
fn shown_sheet(workbook: &Workbook, wanted: SheetId) -> SheetId {
    match workbook.sheet(wanted) {
        Some(sheet) if !sheet.hidden() => wanted,
        _ => workbook
            .sheets()
            .iter()
            .find(|sheet| !sheet.hidden())
            .unwrap_or(&workbook.sheets()[0])
            .id(),
    }
}

/// A column width in Excel's characters, in logical pixels at 100%: 7
/// pixels a digit of Calibri 11 and 5 of padding, as Excel draws it.
pub(super) fn column_pixels(width: f64) -> f32 {
    if width <= 0.0 {
        0.0
    } else {
        (width * 7.0 + 5.0).round() as f32
    }
}

/// The other way: pixels back to characters, for a column resized.
pub(super) fn column_chars(pixels: f32) -> f64 {
    if pixels <= 0.0 {
        0.0
    } else {
        ((f64::from(pixels) - 5.0) / 7.0 * 100.0).round().max(0.0) / 100.0
    }
}

/// A row height in points, in pixels at 96 to the inch.
pub(super) fn row_pixels(points: f64) -> f32 {
    (points * 96.0 / 72.0).round() as f32
}

pub(super) fn row_points(pixels: f32) -> f64 {
    (f64::from(pixels) * 72.0 / 96.0 * 4.0).round() / 4.0
}

/// The grid's own text size where a style names none, as neo-ui draws it.
const GRID_TEXT: f32 = 14.;
/// The padding either side of a cell's text, and the line height, as
/// neo-ui's grid lays them out.
const CELL_PAD: f32 = 2.;
const LINE_HEIGHT: f32 = 1.25;
/// What a fitted column adds to its widest text: the padding either side
/// and a pixel or so, so that a number never turns into #s.
pub(super) const FIT_ROOM: f32 = 2. * CELL_PAD + 3.;

/// A style's text size in logical pixels.
fn text_size(style: &CellStyle) -> f32 {
    style
        .font_size
        .map_or(GRID_TEXT, |points| points * 96. / 72.)
}

/// The run a style's text is drawn in: its font, or the window's.
fn text_run(window: &Window, len: usize, style: &CellStyle) -> TextRun {
    let family: SharedString = style.font.clone().map_or_else(
        || window.text_style().font_family.clone(),
        SharedString::from,
    );
    let mut font = gpui_kit::font(family);
    if style.bold {
        font.weight = FontWeight::BOLD;
    }
    if style.italic {
        font.style = FontStyle::Italic;
    }
    TextRun {
        len,
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// How wide `text` is on one line in a style's font, in logical pixels at
/// 100%.
pub(super) fn text_width(window: &mut Window, text: &str, style: &CellStyle) -> f32 {
    let line = text.replace(['\n', '\r'], " ");
    let run = text_run(window, line.len(), style);
    f32::from(
        window
            .text_system()
            .layout_line(&line, px(text_size(style)), &[run], None)
            .width,
    )
}

/// How many lines `text` takes wrapped to `room` pixels.
pub(super) fn wrapped_lines(
    window: &mut Window,
    text: &str,
    style: &CellStyle,
    room: f32,
) -> usize {
    let run = text_run(window, text.len(), style);
    window
        .text_system()
        .shape_text(
            SharedString::from(text.to_owned()),
            px(text_size(style)),
            &[run],
            Some(px(room)),
            None,
        )
        .map_or(1, |lines| {
            lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum::<usize>()
                .max(1)
        })
}

impl SheetGrid {
    /// The widest text in column `col` of the sheet shown, among the rows
    /// `rows` when given; `None` when it holds nothing there.
    pub(super) fn widest_in(
        &self,
        col: u32,
        rows: Option<std::ops::RangeInclusive<u32>>,
        window: &mut Window,
    ) -> Option<f32> {
        let sheet = self.current_sheet();
        let merges = &sheet.props().merges;
        let mut widest: Option<f32> = None;
        for (at, cell) in sheet.cells() {
            if at.col != col || cell.is_blank() {
                continue;
            }
            if rows.as_ref().is_some_and(|rows| !rows.contains(&at.row)) {
                continue;
            }
            if merges
                .iter()
                .any(|merge| merge.contains(at) && merge.start.col != merge.end.col)
            {
                continue;
            }
            let style = self.workbook.style(cell.style);
            let text = self.workbook.display(self.sheet, at);
            let width = text
                .split('\n')
                .map(|line| text_width(window, line, style))
                .fold(0., f32::max);
            widest = Some(widest.map_or(width, |widest| widest.max(width)));
        }
        widest
    }
}

pub(super) fn to_ref(at: GridCell) -> CellRef {
    CellRef::new(at.row, at.col)
}

pub(super) fn to_cell(at: CellRef) -> GridCell {
    GridCell::new(at.row, at.col)
}

pub(super) fn to_range(range: CellRange) -> GridRange {
    GridRange::new(to_cell(range.start), to_cell(range.end))
}

pub(super) fn to_cell_range(range: GridRange) -> CellRange {
    CellRange::new(to_ref(range.start), to_ref(range.end))
}

fn colour(color: Color) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.,
        g: f32::from(color.g) / 255.,
        b: f32::from(color.b) / 255.,
        a: 1.,
    }
    .into()
}

fn stroke(line: Option<BorderLine>) -> Option<BorderStroke> {
    line.map(|line| BorderStroke {
        style: match line.kind {
            BorderKind::Thin => BorderStyle::Thin,
            BorderKind::Medium => BorderStyle::Medium,
            BorderKind::Thick => BorderStyle::Thick,
            BorderKind::Dashed => BorderStyle::Dashed,
            BorderKind::Dotted => BorderStyle::Dotted,
            BorderKind::Double => BorderStyle::Double,
        },
        color: line.color.map(colour),
    })
}

/// How the grid draws a style. The font is named only where the style
/// names one, so that cells without fall back on the grid's.
fn look_of(style: &CellStyle) -> CellLook {
    CellLook {
        font: style.font.clone().map(SharedString::from),
        size: style.font_size.map(|points| px(points * 96. / 72.)),
        bold: style.bold,
        italic: style.italic,
        underline: style.underline,
        strike: style.strike,
        color: style.color.map(colour),
        fill: style.fill.map(colour),
        align: match style.h_align {
            HAlign::General => CellAlign::General,
            HAlign::Left => CellAlign::Left,
            HAlign::Center => CellAlign::Center,
            HAlign::Right => CellAlign::Right,
            HAlign::Fill => CellAlign::Fill,
            HAlign::Justify => CellAlign::Justify,
            HAlign::CenterAcross => CellAlign::CenterAcross,
        },
        v_align: match style.v_align {
            VAlign::Top => CellVAlign::Top,
            VAlign::Center => CellVAlign::Center,
            VAlign::Bottom => CellVAlign::Bottom,
        },
        wrap: style.wrap,
        borders: CellBorders {
            left: stroke(style.borders.left),
            right: stroke(style.borders.right),
            top: stroke(style.borders.top),
            bottom: stroke(style.borders.bottom),
        },
    }
}

/// The cells of `ranges`, at most [`MOST_CELLS`] of them.
fn cells_of(ranges: &[GridRange]) -> impl Iterator<Item = GridCell> + '_ {
    ranges
        .iter()
        .flat_map(|range| {
            range
                .rows()
                .flat_map(move |row| range.cols().map(move |col| GridCell::new(row, col)))
        })
        .take(MOST_CELLS as usize)
}

fn too_many(range: GridRange) -> bool {
    u64::from(range.end.row - range.start.row + 1) * u64::from(range.end.col - range.start.col + 1)
        > MOST_CELLS
}

impl GridDelegate for SheetGrid {
    fn cell(&self, at: GridCell, _: &App) -> Option<CellView> {
        let cell = self.current_sheet().cell(to_ref(at))?;
        let kind = match cell.computed() {
            Value::Number(_) => CellKind::Number,
            Value::Bool(_) => CellKind::Logical,
            Value::Error(_) => CellKind::Error,
            Value::Empty | Value::Text(_) => CellKind::Text,
        };
        // 显示公式: formulas as they were typed, values unformatted.
        let (text, kind) = match &cell.content {
            CellContent::Formula { text, .. } if self.show_formulas => {
                (format!("={text}"), CellKind::Text)
            }
            CellContent::Value(value) if self.show_formulas => (value.display(), kind),
            _ => (self.workbook.display(self.sheet, to_ref(at)), kind),
        };
        let mut view = CellView::text(text).kind(kind);
        view.look = self.looks.get(cell.style.0 as usize).cloned().flatten();
        Some(view)
    }

    /// A formula with its `=`; a value as Excel's General format writes it,
    /// whatever format it is shown in.
    fn edit_text(&self, at: GridCell, _: &App) -> SharedString {
        let Some(cell) = self.current_sheet().cell(to_ref(at)) else {
            return SharedString::default();
        };
        match &cell.content {
            CellContent::Formula { text, .. } => format!("={text}").into(),
            CellContent::Value(value) => value.display().into(),
        }
    }

    fn commit(
        &mut self,
        commit: CellCommit,
        _: &mut Window,
        _: &mut Context<DataGrid<Self>>,
    ) -> Result<(), SharedString> {
        let sheet = self.sheet;
        let cells: Vec<GridCell> = if commit.to_selection {
            cells_of(&commit.ranges).collect()
        } else {
            vec![commit.cell]
        };
        self.edit(|tx| {
            for at in cells {
                tx.set_input(sheet, to_ref(at), &commit.text)?;
            }
            Ok(())
        })
        .map_err(|error| SharedString::from(error.to_string()))
    }

    fn used_range(&self, _: &App) -> Option<GridRange> {
        self.current_sheet().used_range().map(to_range)
    }

    fn copy(
        &mut self,
        selection: &GridSelection,
        cut: bool,
        _: &mut Window,
        cx: &mut Context<DataGrid<Self>>,
    ) {
        let range = selection.last();
        if too_many(range) {
            return;
        }
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| {
                range
                    .cols()
                    .map(|col| {
                        let at = GridCell::new(row, col);
                        // Excel copies what a cell shows, and a formula
                        // as itself.
                        match self.current_sheet().cell(to_ref(at)) {
                            Some(cell) if cell.formula_text().is_some() => {
                                self.edit_text(at, cx).to_string()
                            }
                            Some(_) => self.workbook.display(self.sheet, to_ref(at)),
                            None => String::new(),
                        }
                    })
                    .collect()
            })
            .collect();
        let text = tsv::encode(&rows);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.copied = Some(Copied {
            sheet: self.sheet,
            range: to_cell_range(range),
            cut,
            spent: false,
            text,
        });
    }

    fn paste(
        &mut self,
        selection: &GridSelection,
        _: &mut Window,
        cx: &mut Context<DataGrid<Self>>,
    ) {
        if super::objects::on_clipboard(cx) {
            self.objects_pasted = true;
            cx.notify();
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        match self.paste_text(&text, selection.last(), PasteOptions::default()) {
            Ok(pasted) => self.pasted = pasted,
            Err(error) => self.problem = Some(error.to_string()),
        }
        cx.notify();
    }

    fn clear(
        &mut self,
        selection: &GridSelection,
        _: &mut Window,
        cx: &mut Context<DataGrid<Self>>,
    ) {
        let sheet = self.sheet;
        let ranges: Vec<CellRange> = selection
            .ranges()
            .iter()
            .map(|range| to_cell_range(*range))
            .collect();
        let _ = self.edit(|tx| {
            for range in ranges {
                tx.clear_contents(sheet, range)?;
            }
            Ok(())
        });
        cx.notify();
    }

    /// Wide enough for the widest text in the column, in its own font, as
    /// a double click on Excel's header edge makes it; the default width
    /// when the column holds nothing. Merged cells that span columns are
    /// left out, as Excel leaves them.
    fn fit_column(
        &mut self,
        col: u32,
        window: &mut Window,
        _: &mut Context<DataGrid<Self>>,
    ) -> Option<Pixels> {
        let widest = self.widest_in(col, None, window);
        Some(px(widest.map_or_else(
            || column_pixels(kernova_sheet::DEFAULT_COLUMN_WIDTH),
            |width| (width + FIT_ROOM).ceil(),
        )))
    }

    /// Tall enough for the tallest text in the row, its wrapped lines
    /// counted; never under the default height.
    fn fit_row(
        &mut self,
        row: u32,
        window: &mut Window,
        _: &mut Context<DataGrid<Self>>,
    ) -> Option<Pixels> {
        let sheet = self.current_sheet();
        let props = sheet.props();
        let mut tallest = row_pixels(kernova_sheet::DEFAULT_ROW_HEIGHT);
        for (at, cell) in sheet.cells() {
            if at.row != row || cell.is_blank() {
                continue;
            }
            if props
                .merges
                .iter()
                .any(|merge| merge.contains(at) && merge.start.row != merge.end.row)
            {
                continue;
            }
            let style = self.workbook.style(cell.style);
            let size = text_size(style);
            let text = self.workbook.display(self.sheet, at);
            let lines = if style.wrap {
                let room = column_pixels(
                    props
                        .columns
                        .get(&at.col)
                        .copied()
                        .unwrap_or(kernova_sheet::DEFAULT_COLUMN_WIDTH),
                ) - 2. * CELL_PAD;
                wrapped_lines(window, &text, style, room.max(1.))
            } else {
                1
            };
            let height = lines as f32 * size * LINE_HEIGHT + 2. * CELL_PAD;
            tallest = tallest.max(height.ceil());
        }
        Some(px(tallest))
    }

    fn function_names(&self) -> &[SharedString] {
        &self.functions
    }

    /// The references in the formula being typed, as Excel outlines them:
    /// those on the sheet shown are drawn on it.
    fn formula_references(&self, text: &str, _: &App) -> Vec<FormulaReference> {
        let own = self.current_sheet().name();
        kernova_sheet::formula::references_in(text)
            .into_iter()
            .map(|found| FormulaReference {
                span: found.span,
                range: to_range(found.range),
                this_sheet: found
                    .sheet
                    .as_deref()
                    .is_none_or(|sheet| kernova_sheet::same_sheet_name(sheet, own)),
            })
            .collect()
    }
}
