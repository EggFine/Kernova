//! What the grid shows of a workbook: the cells of its active sheet with
//! their looks, read from `kernova_sheet`, and every change the grid asks
//! for made through `Workbook::edit`, so that it can be undone.

use super::arrays::PART_OF_ARRAY;
use super::letters::{Letters, has_chinese, text_size};
use super::typing;
use crate::file_window::By;
use gpui_kit::*;
use kernova_sheet::{
    BorderKind, BorderLine, Calculation, CellContent, CellRange, CellRef, CellStyle, Color,
    EditError, HAlign, History, Origin, PasteOptions, PasteWhat, RequestId, RequestState, Revision,
    Sheet, SheetId, SheetSetting, Step, Theme, Transaction, Tx, VAlign, Value, Workbook,
};
use neo_ui::grid::{
    AxisSizes, BorderStroke, BorderStyle, CellAlign, CellBorders, CellCommit, CellKind, CellLook,
    CellVAlign, CellView, DataGrid, FormulaReference, GridCell, GridDelegate, GridRange,
    GridSelection, tsv,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

/// The most cells one copy, paste, fill or Ctrl+Enter takes, so that a
/// whole column selected does not stall the window.
pub(super) const MOST_CELLS: u64 = 200_000;

/// The undo limit, as `History::default`'s.
const UNDO_LIMIT: usize = 1000;

/// The grid's delegate: the workbook, its history, and the sheet shown.
#[derive(Default)]
struct VisualCache {
    key: Option<(SheetId, u64)>,
    ranges: HashMap<CellRange, Option<(f64, f64)>>,
    bars: HashMap<CellRef, (u32, f32, f32)>,
}

pub(crate) struct SheetGrid {
    visuals: RefCell<VisualCache>,
    pub(super) workbook: Workbook,
    history: History,
    /// The sheet the grid shows.
    pub(super) sheet: SheetId,
    /// Each style's look, by `StyleId`; `None` for the default style.
    looks: Vec<Option<Looks>>,
    /// The theme they were made for.
    themed: Theme,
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
    /// The array that the active cell is part of, outlined in this colour.
    pub(super) spill: Option<CellRange>,
    pub(super) spill_colour: Hsla,
    /// The cells that what is being typed is entered into as an array
    /// formula.
    pub(super) entering: Option<CellRange>,
    /// The formula that 函数参数 has made so far, for the formula bar.
    pub(super) writing: Option<SharedString>,
    /// What was last selected and its [`Summary`], until something changes:
    /// the status bar asks each time the window is drawn.
    summed: RefCell<Option<(SheetId, GridSelection, Summary)>>,
    /// The columns that were made wider for a number typed into them.
    widened: Widened,
    /// How wide letters are, and what stands in for fonts there are not.
    pub(super) letters: Rc<Letters>,
}

impl SheetGrid {
    pub(crate) fn new(workbook: Workbook) -> Self {
        let sheet = shown_sheet(&workbook, workbook.active());
        let history = History::new(UNDO_LIMIT);
        let saved = Some(history.revision());
        let mut grid = SheetGrid {
            visuals: RefCell::default(),
            workbook,
            history,
            sheet,
            looks: Vec::new(),
            themed: Theme::default(),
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
            spill: None,
            spill_colour: Hsla::default(),
            entering: None,
            writing: None,
            summed: RefCell::default(),
            widened: Widened::default(),
            letters: Rc::default(),
        };
        grid.rebuild_looks();
        grid.rebuild_completions();
        grid
    }

    /// The same, drawn in the fonts there are.
    pub(super) fn with_letters(mut self, letters: Rc<Letters>) -> Self {
        self.set_letters(letters);
        self
    }

    pub(super) fn set_letters(&mut self, letters: Rc<Letters>) {
        self.letters = letters;
        self.rebuild_looks();
    }

    /// A number in 常规 as its column has room for it: Excel shows fewer
    /// decimals before it shows #s.
    fn narrowed(&self, at: CellRef, number: f64, full: &str, cx: &App) -> Option<String> {
        let style = self.workbook.cell_style(self.sheet, at);
        if !kernova_sheet::format::is_general(style.format_code()) {
            return None;
        }
        let sheet = self.current_sheet();
        let cols = sheet
            .merge_at(at)
            .map_or(at.col..=at.col, |merge| merge.start.col..=merge.end.col);
        let width: f32 = cols.map(|col| column_pixels(sheet.column_width(col))).sum();
        // The line beside the cell takes a pixel.
        let room = width - 2. * CELL_PAD - 1.;
        self.letters
            .narrowed(&self.workbook, (number, full), style, room, cx)
    }

    /// The formula, with its `=`, whose value spilled over a cell shows
    /// there; `None` for its own cell and for cells of their own.
    pub(super) fn spilled_formula(&self, at: CellRef) -> Option<String> {
        let spill = self.workbook.spill_at(self.sheet, at)?;
        if spill.start == at {
            return None;
        }
        let from = self.current_sheet().cell(spill.start)?;
        Some(format!("={}", from.formula_text()?))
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
        let broken = self.workbook.broken_arrays();
        let (value, transaction) = self.workbook.edit(Origin::User, f)?;
        self.keep_arrays(broken, &transaction)?;
        if !transaction.is_empty() {
            self.history.record(transaction);
            self.after_change();
        }
        Ok(value)
    }

    /// Takes an edit back at once, saying why, if it changed a part of an
    /// array formula: there were `broken` ones before.
    fn keep_arrays(&mut self, broken: usize, transaction: &Transaction) -> Result<(), EditError> {
        if self.workbook.broken_arrays() > broken {
            self.workbook.apply(&transaction.inverted())?;
            return Err(EditError::Invalid(PART_OF_ARRAY));
        }
        Ok(())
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
        let broken = self.workbook.broken_arrays();
        let mut behind = false;
        let (value, transaction) = self.workbook.edit(by.origin(), |tx| {
            behind = tx.workbook().active() != shown;
            if behind {
                tx.set_active(shown)?;
            }
            f(tx)
        })?;
        self.keep_arrays(broken, &transaction)?;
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

    /// Changes 计算选项, which is no edit to undo but goes into the file.
    pub(super) fn set_calculation(&mut self, options: Calculation) {
        if options != self.workbook.calculation() {
            self.workbook.set_calculation(options);
            self.values_changed();
            self.mark_modified();
        }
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

    /// To be told of anything that gives formulas other values.
    pub(super) fn values_changed(&mut self) {
        *self.summed.get_mut() = None;
    }

    /// After any change: the looks again if the styles changed, and the
    /// sheet shown kept to one the workbook still has.
    fn after_change(&mut self) {
        self.values_changed();
        if self.looks.len() != self.workbook.styles().len() || self.themed != *self.workbook.theme()
        {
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
            .map(|style| {
                (!style.is_default()).then(|| Looks::of(&self.letters, &self.workbook, style))
            })
            .collect();
        self.themed = self.workbook.theme().clone();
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
        let mut summed = self.summed.borrow_mut();
        if let Some((sheet, of, summary)) = &*summed
            && (*sheet, of) == (self.sheet, selection)
        {
            return *summary;
        }
        let mut summary = Summary::default();
        let ranges = selection.ranges();
        for (i, range) in ranges.iter().enumerate() {
            let range = to_cell_range(*range);
            for (at, value) in self.workbook.filled_in(self.sheet, range) {
                // A cell selected twice counts once.
                if ranges[..i].iter().any(|range| range.contains(to_cell(at))) {
                    continue;
                }
                match &*value {
                    Value::Empty => {}
                    Value::Number(n) => {
                        summary.count += 1;
                        summary.numbers += 1;
                        summary.sum += n;
                    }
                    _ => summary.count += 1,
                }
            }
        }
        *summed = Some((self.sheet, selection.clone(), summary));
        summary
    }

    /// Pastes the clipboard's `text` into `target` as `options` asks. What
    /// was copied here pastes as Excel's paste does, with its styles,
    /// formulas and merges, and what was cut moves; other text is typed
    /// into the cells from the top left. Gives the cells pasted.
    pub(super) fn paste_text(
        &mut self,
        item: &ClipboardItem,
        target: GridRange,
        options: PasteOptions,
    ) -> Result<Option<CellRange>, EditError> {
        let sheet = self.sheet;
        let target = to_cell_range(target);
        let Some(text) = item.text() else {
            return Ok(None);
        };
        let text = text.as_str();
        let copied = self
            .copied
            .as_ref()
            .filter(|copied| {
                // GPUI on Windows normalises CF_UNICODETEXT to LF on read.
                // Plain TSV from a different copy must never authorise a cut.
                item.metadata() == Some(&copied.token)
                    && (copied.text == text || copied.text.replace("\r\n", "\n") == text)
            })
            .cloned();
        match copied {
            // What was cut pastes once, as in Excel.
            Some(copied) if copied.spent => Ok(None),
            Some(copied) if copied.cut && copied.revision == self.revision() => {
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
                self.keeps_arrays(copied.sheet, &[copied.range])?;
                self.edit_range(|tx| {
                    tx.move_range(copied.sheet, copied.range, sheet, target.start)?;
                    Ok(moved)
                })?;
                self.copied = Some(Copied {
                    spent: true,
                    ..copied
                });
                Ok(Some(moved))
            }
            Some(copied) => self
                .edit_range(|tx| tx.paste_cells(&copied.cells, sheet, target, options))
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
                let pasted = CellRange::new(
                    target.start,
                    CellRef::new(
                        (target.start.row + tall - 1).min(kernova_sheet::MAX_ROWS - 1),
                        (target.start.col + wide - 1).min(kernova_sheet::MAX_COLS - 1),
                    ),
                );
                self.edit_range(|tx| {
                    Self::put_rows(tx, sheet, target.start, &rows, skip)?;
                    Ok(pasted)
                })
                .map(Some)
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
    cells: Arc<kernova_sheet::CopiedCells>,
    revision: Revision,
    token: String,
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

/// The padding either side of a cell's text, and the line height, as
/// neo-ui's grid lays them out.
const CELL_PAD: f32 = 2.;
const LINE_HEIGHT: f32 = 1.25;
/// What a fitted column adds to its widest text: the padding either side
/// and a pixel or so, so that a number never turns into #s.
pub(super) const FIT_ROOM: f32 = 2. * CELL_PAD + 3.;

/// How many of the texts that look widest are laid out to fit a column.
const MEASURED: usize = 12;

impl SheetGrid {
    /// The widest text in column `col` of the sheet shown, among the rows
    /// `rows` when given; `None` when it holds nothing there.
    pub(super) fn widest_in(
        &self,
        col: u32,
        rows: Option<std::ops::RangeInclusive<u32>>,
        window: &mut Window,
        cx: &App,
    ) -> Option<f32> {
        let merges = &self.current_sheet().props().merges;
        let (first, last) = rows.map_or((0, kernova_sheet::MAX_ROWS - 1), |rows| {
            (*rows.start(), *rows.end())
        });
        let range = CellRange::new(CellRef::new(first, col), CellRef::new(last, col));
        // The few that look widest are laid out to find out.
        let mut wide: Vec<(f32, CellRef, String)> = Vec::new();
        for (at, _) in self.workbook.filled_in(self.sheet, range) {
            if merges
                .iter()
                .any(|merge| merge.contains(at) && merge.start.col != merge.end.col)
            {
                continue;
            }
            let style = self.workbook.cell_style(self.sheet, at);
            for line in self.workbook.display(self.sheet, at).split('\n') {
                let about = self.letters.about(&self.workbook, line, style, cx);
                let about = about.unwrap_or(line.len() as f32);
                if wide.len() == MEASURED && wide[MEASURED - 1].0 >= about {
                    continue;
                }
                let place = wide.partition_point(|(width, ..)| *width >= about);
                wide.insert(place, (about, at, line.to_owned()));
                wide.truncate(MEASURED);
            }
        }
        wide.iter()
            .map(|(_, at, line)| {
                let style = self.workbook.cell_style(self.sheet, *at);
                self.letters.width(window, &self.workbook, line, style)
            })
            .reduce(f32::max)
    }
}

/// Columns that nobody chose a width for, though they have one: they were
/// made wider for what was typed into them.
#[derive(Clone, Default)]
struct Widened(HashMap<(SheetId, u32), f64>);

impl Widened {
    /// Whether a column's width may be changed for what is typed into it:
    /// not if someone has chosen it.
    fn takes(&self, workbook: &Workbook, sheet: SheetId, col: u32) -> bool {
        let own = workbook
            .sheet(sheet)
            .and_then(|sheet| sheet.props().columns.get(&col).copied());
        own.is_none_or(|width| self.0.get(&(sheet, col)) == Some(&width))
    }
}

/// The width a column needs, in characters, to show the number just typed
/// into a cell, if it is too narrow for that.
fn room_for(
    workbook: &Workbook,
    letters: &Letters,
    sheet: SheetId,
    at: CellRef,
    window: &mut Window,
) -> Option<f64> {
    let there = workbook.sheet(sheet)?;
    let cell = there.cell(at)?;
    if !matches!(cell.content, CellContent::Value(Value::Number(_))) || there.merge_at(at).is_some()
    {
        return None;
    }
    let style = workbook.style(cell.style);
    let text = workbook.display(sheet, at);
    let needed = (letters.width(window, workbook, &text, style) + FIT_ROOM).ceil();
    let now = column_pixels(there.column_width(at.col));
    (needed > now).then(|| column_chars(needed).min(kernova_sheet::MAX_COLUMN_WIDTH))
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

/// Draws a thin line round an array, on the edges `at` has of it.
fn outline(borders: &mut CellBorders, spill: CellRange, at: CellRef, colour: Hsla) {
    let line = Some(BorderStroke {
        style: BorderStyle::Thin,
        color: Some(colour),
    });
    for (side, on) in [
        (&mut borders.top, at.row == spill.start.row),
        (&mut borders.bottom, at.row == spill.end.row),
        (&mut borders.left, at.col == spill.start.col),
        (&mut borders.right, at.col == spill.end.col),
    ] {
        if on {
            *side = line;
        }
    }
}

/// How the grid draws a style. The font is named only where the style
/// names one, so that cells without fall back on the grid's.
/// How the cells of a style look.
struct Looks {
    look: Arc<CellLook>,
    /// Text with Chinese in it, where its font is another.
    chinese: Option<Arc<CellLook>>,
}

impl Looks {
    fn of(letters: &Letters, workbook: &Workbook, style: &CellStyle) -> Looks {
        let font = letters.family(workbook, style, false);
        let other = letters
            .family(workbook, style, true)
            .filter(|other| Some(other) != font.as_ref());
        let look = |font| {
            Arc::new(CellLook {
                font,
                ..look_of(style)
            })
        };
        Looks {
            chinese: other.map(|other| look(Some(other))),
            look: look(font),
        }
    }

    fn for_text(&self, text: &str) -> Arc<CellLook> {
        match &self.chinese {
            Some(chinese) if has_chinese(text) => chinese.clone(),
            _ => self.look.clone(),
        }
    }
}

fn look_of(style: &CellStyle) -> CellLook {
    CellLook {
        font: None,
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

impl SheetGrid {
    /// What editing a cell starts from: a formula with its `=`; a value as
    /// Excel's General format writes it, whatever format it is shown in. A
    /// cell that a formula has spilled over shows that formula.
    pub(super) fn own_text(&self, at: CellRef) -> SharedString {
        if let Some(formula) = self.array_formula(at) {
            return formula.into();
        }
        let filled = self
            .current_sheet()
            .cell(at)
            .is_some_and(|cell| cell.content != CellContent::Value(Value::Empty));
        if filled {
            return self.workbook.typed(self.sheet, at).into();
        }
        self.spilled_formula(at).unwrap_or_default().into()
    }
}

impl GridDelegate for SheetGrid {
    fn cell(&self, at: GridCell, cx: &App) -> Option<CellView> {
        let place = to_ref(at);
        let cell = self.current_sheet().cell(place);
        let value = self.workbook.value(self.sheet, place);
        let outlined = self.spill.filter(|spill| spill.contains(place));
        if cell.is_none() && value.is_empty() && outlined.is_none() {
            return None;
        }
        let kind = match &value {
            Value::Number(_) => CellKind::Number,
            Value::Bool(_) => CellKind::Logical,
            Value::Error(_) => CellKind::Error,
            Value::Empty | Value::Text(_) => CellKind::Text,
        };
        // 显示公式: formulas as they were typed, values unformatted.
        let (text, kind) = match cell.map(|cell| &cell.content) {
            Some(CellContent::Formula { text, .. }) if self.show_formulas => {
                let text = format!("={text}");
                (self.array_formula(place).unwrap_or(text), CellKind::Text)
            }
            _ if self.show_formulas => match &value {
                Value::Number(n) => (kernova_sheet::formula::ast::number_text(*n), kind),
                other => (other.display(), kind),
            },
            _ => (self.workbook.display(self.sheet, place), kind),
        };
        let narrowed = match &value {
            Value::Number(n) if !self.show_formulas => self.narrowed(place, *n, &text, cx),
            _ => None,
        };
        let text = narrowed.unwrap_or(text);
        let looks = cell.and_then(|cell| self.looks.get(cell.style.0 as usize)?.as_ref());
        let look = looks.map(|looks| looks.for_text(&text));
        let mut view = CellView::text(text).kind(kind);
        view.look = look;
        if let Value::Number(n) = &value
            && !self.show_formulas
        {
            self.visual_style(place, *n, &mut view);
        }
        if let Some(bg) = self.workbook.highlight(self.sheet, place, &value) {
            let mut look = view.look.as_deref().cloned().unwrap_or_default();
            look.fill = Some(colour(bg));
            view.look = Some(Arc::new(look));
        }
        if let Some(spill) = outlined {
            let mut look = view.look.as_deref().cloned().unwrap_or_default();
            outline(&mut look.borders, spill, place, self.spill_colour);
            view.look = Some(Arc::new(look));
        }
        Some(view)
    }

    fn edit_text(&self, at: GridCell, _: &App) -> SharedString {
        // While 函数参数 is filled in the bar shows its formula, whatever
        // cells are being picked.
        match &self.writing {
            Some(formula) => formula.clone(),
            None => self.own_text(to_ref(at)),
        }
    }

    /// Then the formula is made in 函数参数 alone.
    fn is_editable(&self, _: GridCell, _: &App) -> bool {
        self.writing.is_none()
    }

    fn commit(
        &mut self,
        commit: CellCommit,
        window: &mut Window,
        cx: &mut Context<DataGrid<Self>>,
    ) -> Result<(), SharedString> {
        if let Some(done) = self.commit_array(&commit) {
            return done;
        }
        // The formula that a cell's value is spilled from is shown there but
        // is not its own: left as it is, nothing changes.
        if !commit.to_selection
            && self
                .spilled_formula(to_ref(commit.cell))
                .is_some_and(|formula| formula == *commit.text)
        {
            return Ok(());
        }
        // Nor does a value left as it is, which may have more to it than
        // its text says: digits past the 15th, parts of a second.
        let at = to_ref(commit.cell);
        if !commit.to_selection
            && let Some(cell) = self.current_sheet().cell(at)
            && matches!(&cell.content, CellContent::Value(value) if !value.is_empty())
            && self.workbook.typed(self.sheet, at) == *commit.text
        {
            return Ok(());
        }
        let sheet = self.sheet;
        let cells: Vec<GridCell> = if commit.to_selection {
            cells_of(&commit.ranges).collect()
        } else {
            vec![commit.cell]
        };
        let ranges: Vec<CellRange> = match commit.to_selection {
            true => commit.ranges.iter().map(|r| to_cell_range(*r)).collect(),
            false => Vec::new(),
        };
        let places: Vec<CellRef> = cells.iter().map(|at| to_ref(*at)).collect();
        let prefs = crate::state::current(cx).typing;
        let letters = self.letters.clone();
        let mut widened = self.widened.clone();
        let done = self.keeps_arrays(sheet, &ranges).and_then(|()| {
            self.edit(|tx| {
                typing::fill(tx, sheet, &places, &commit.text, &prefs)?;
                let cols: BTreeSet<u32> = cells.iter().map(|at| at.col).collect();
                for col in cols {
                    let at = cells.iter().find(|at| at.col == col).copied();
                    let at = to_ref(at.unwrap_or(commit.cell));
                    if let Some(width) = room_for(tx.workbook(), &letters, sheet, at, window)
                        && widened.takes(tx.workbook(), sheet, col)
                    {
                        tx.set_column_width(sheet, col, Some(width))?;
                        widened.0.insert((sheet, col), width);
                    }
                }
                Ok(())
            })
        });
        if done.is_ok() {
            self.widened = widened;
        }
        done.map_err(|error| SharedString::from(error.to_string()))
    }

    fn used_range(&self, _: &App) -> Option<GridRange> {
        self.workbook.used_range(self.sheet).map(to_range)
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
                                self.own_text(to_ref(at)).to_string()
                            }
                            _ => self.workbook.display(self.sheet, to_ref(at)),
                        }
                    })
                    .collect()
            })
            .collect();
        let text = tsv::encode(&rows);
        let Ok(cells) = self.workbook.copy_cells(self.sheet, to_cell_range(range)) else {
            return;
        };
        use std::sync::atomic::{AtomicU64, Ordering};
        static CLIP: AtomicU64 = AtomicU64::new(0);
        let token = format!(
            "kernova-sheet-{}-{}",
            std::process::id(),
            CLIP.fetch_add(1, Ordering::Relaxed)
        );
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(
            text.clone(),
            token.clone(),
        ));
        self.copied = Some(Copied {
            token,
            revision: self.revision(),
            cells: Arc::new(cells),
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
        let Some(text) = cx.read_from_clipboard() else {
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
        let whole = self.keeps_arrays(sheet, &ranges);
        let cleared = whole.and_then(|()| {
            self.edit(|tx| {
                for range in ranges {
                    tx.clear_contents(sheet, range)?;
                }
                Ok(())
            })
        });
        self.problem = cleared.err().map(|error| error.to_string());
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
        cx: &mut Context<DataGrid<Self>>,
    ) -> Option<Pixels> {
        let widest = self.widest_in(col, None, window, cx);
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
        let last = CellRef::new(row, kernova_sheet::MAX_COLS - 1);
        let whole = CellRange::new(CellRef::new(row, 0), last);
        for (at, _) in self.workbook.filled_in(self.sheet, whole) {
            if props
                .merges
                .iter()
                .any(|merge| merge.contains(at) && merge.start.row != merge.end.row)
            {
                continue;
            }
            let style = self.workbook.cell_style(self.sheet, at);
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
                self.letters
                    .lines(window, &self.workbook, &text, style, room.max(1.))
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

impl SheetGrid {
    fn visual_style(&self, at: CellRef, n: f64, view: &mut CellView) {
        use kernova_sheet::analysis::Visual;
        for rule in self
            .current_sheet()
            .props()
            .visuals
            .iter()
            .filter(|r| r.range.contains(at))
        {
            let mut cache = self.visuals.borrow_mut();
            let key = (self.sheet, self.changes);
            if cache.key != Some(key) {
                cache.ranges.clear();
                cache.bars.clear();
                cache.key = Some(key);
            }
            let Some((lo, hi)) = *cache
                .ranges
                .entry(rule.range)
                .or_insert_with(|| rule.limits(&self.workbook, self.sheet))
            else {
                continue;
            };
            let ratio = |value: f64, low: f64, high: f64| {
                if low == high {
                    0.5
                } else {
                    ((value - low) / (high - low)).clamp(0., 1.) as f32
                }
            };
            let fraction = ratio(n, lo, hi);
            match rule.visual {
                Visual::Scale { .. } => {
                    let mut look = view.look.as_deref().cloned().unwrap_or_default();
                    look.fill = rule.shade(fraction).map(|color| rgb(color).into());
                    view.look = Some(Arc::new(look));
                }
                Visual::Bar(color) => {
                    let (lo, hi) = (lo.min(0.), hi.max(0.));
                    if lo != hi {
                        cache
                            .bars
                            .insert(at, (color, ratio(0., lo, hi), ratio(n, lo, hi)));
                    }
                }
                Visual::Arrows => {
                    let arrow = if fraction < 0.33 {
                        "↓"
                    } else if fraction < 0.67 {
                        "→"
                    } else {
                        "↑"
                    };
                    view.text = format!("{arrow}  {}", view.text).into();
                }
            }
        }
    }

    pub(super) fn data_bars(grid: Entity<DataGrid<Self>>) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let grid = grid.read(cx);
                let mut cache = grid.delegate().visuals.borrow_mut();
                for (at, (color, zero, end)) in cache.bars.drain() {
                    let Some(rect) = grid.cell_bounds(to_cell(at)) else {
                        continue;
                    };
                    let w = (rect.size.width - px(4.)).max(px(0.));
                    let h = (rect.size.height - px(6.)).max(px(0.));
                    let bar = Bounds::new(
                        point(
                            rect.left() + px(2.) + w * end.min(zero),
                            rect.top() + px(3.),
                        ),
                        size(w * (end - zero).abs(), h),
                    )
                    .intersect(&bounds);
                    if bar.size.width > px(0.) && bar.size.height > px(0.) {
                        let tint: Hsla = rgb(color).into();
                        window.paint_quad(fill(bar, tint.opacity(0.38)));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}
