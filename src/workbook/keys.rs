//! Excel's keys that have no button of their own: F4 in a formula and to
//! repeat what was done last, today's date and the time, the cell above,
//! another sheet, the number formats and the current region.

use super::WorkbookWindow;
use super::arguments::written;
use super::find::current_region;
use super::grid::{SheetGrid, to_range, to_ref};
use super::ribbon::{BorderPreset, PERCENT, THOUSANDS};
use gpui_kit::*;
use kernova_sheet::formula::{call_at_end, function_help, next_absolute, now};
use kernova_sheet::{CellRef, SheetId, Value};
use neo_ui::grid::{EditMode, GridSelection};
use std::ops::Range;
use std::rc::Rc;

actions!(
    kernova_workbook_keys,
    [
        /// F4: in a formula, the reference at the caret from `A1` to
        /// `$A$1`; otherwise what was done last, once more.
        AbsoluteOrRepeat,
        EnterDate,
        EnterTime,
        /// Ctrl+': the formula above, as it is there.
        CopyFormulaAbove,
        /// Ctrl+Shift+": the value above.
        CopyValueAbove,
        /// Ctrl+Shift+A after a function's name: its arguments' names.
        InsertArguments,
        PreviousSheet,
        NextSheet,
        InsertSheet,
        FormatGeneral,
        FormatNumber,
        FormatTime,
        FormatDate,
        FormatCurrency,
        FormatPercent,
        FormatScientific,
        OutlineBorder,
        RemoveBorders,
        SelectRegion,
        SelectRegionOrAll,
        ZoomIn,
        ZoomOut,
        ExpandFormulaBar
    ]
);

/// What F4 repeats: a command as it was given, on whatever is selected by
/// then.
pub(super) type Command =
    Rc<dyn Fn(&mut WorkbookWindow, &mut Window, &mut Context<WorkbookWindow>)>;

/// The command given last, while nothing else has changed the workbook.
#[derive(Default)]
pub(super) struct Repeating {
    last: Option<(kernova_sheet::Revision, Command)>,
    /// Where F4 last changed a range: the text it left, and the range in
    /// it, for the next F4 to go on with all of it.
    range: Option<(String, Range<usize>)>,
}

/// The longest formula Excel takes.
const MOST_FORMULA: usize = 8192;

/// The byte in `text` that is `units` of UTF-16 in.
fn byte_at(text: &str, units: usize) -> usize {
    let mut left = units;
    for (at, c) in text.char_indices() {
        if left == 0 {
            return at;
        }
        left = left.saturating_sub(c.len_utf16());
    }
    text.len()
}

fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

impl WorkbookWindow {
    /// Whether the keys go to the grid, or to what is being typed into it.
    fn at_grid(&self, window: &Window, cx: &App) -> bool {
        let grid = self.grid.read(cx);
        grid.edit().read(cx).is_editing() || self.grid.focus_handle(cx).contains_focused(window, cx)
    }

    /// Notes a command that was just carried out, for F4 to repeat.
    pub(super) fn done(
        &mut self,
        cx: &App,
        command: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let revision = self.sheet_grid(cx).revision();
        self.repeating.last = Some((revision, Rc::new(command)));
    }

    /// Repeats the last command, if nothing else was done since. Whether
    /// there was one.
    pub(super) fn repeat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = self.sheet_grid(cx).revision();
        let last = self.repeating.last.as_ref();
        let Some(command) = last
            .filter(|(revision, _)| *revision == now)
            .map(|(_, command)| command.clone())
        else {
            return false;
        };
        command(self, window, cx);
        true
    }

    fn absolute_or_repeat(
        &mut self,
        _: &AbsoluteOrRepeat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.at_grid(window, cx) {
            return cx.propagate();
        }
        if !self.grid.read(cx).edit().read(cx).is_editing() {
            self.repeat(window, cx);
            return;
        }
        let before = self.repeating.range.take();
        self.repeating.range = self.grid.update(cx, |grid, cx| {
            let edit = grid.edit();
            let text = edit.read(cx).text(cx).to_string();
            if !text.starts_with('=') {
                return None;
            }
            let selected = grid.selected_text_range(true, window, cx)?.range;
            let mut selected = byte_at(&text, selected.start)..byte_at(&text, selected.end);
            if let Some((_, range)) =
                before.filter(|(left, range)| *left == text && selected == (range.end..range.end))
            {
                selected = range;
            } else if edit.read(cx).mode() == Some(EditMode::Point) {
                // What the arrows or the mouse point at changes as a whole.
                let references = edit.read(cx).references();
                if let Some(pointed) = references.iter().find(|r| r.span.end == selected.end) {
                    selected = pointed.span.clone();
                }
            }
            let (span, new) = next_absolute(&text, selected.clone())?;
            let place = units(&text[..span.start])..units(&text[..span.end]);
            grid.replace_text_in_range(Some(place), &new, window, cx);
            let after = format!("{}{new}{}", &text[..span.start], &text[span.end..]);
            // One end of a range stays the only one.
            let whole = selected.start <= span.start && !selected.is_empty();
            whole.then(|| (after, span.start..span.start + new.len()))
        });
    }

    /// F9 in a formula being typed: what is selected of it becomes what it
    /// gives, and with nothing selected the whole formula does. Whether a
    /// formula is being typed.
    pub(super) fn work_out(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.grid.update(cx, |grid, cx| {
            let edit = grid.edit();
            let edit = edit.read(cx);
            let text = edit.text(cx).to_string();
            if !edit.is_editing() || !text.starts_with('=') {
                return false;
            }
            let at = to_ref(edit.target());
            let selected = grid
                .selected_text_range(true, window, cx)
                .map_or(0..0, |selection| selection.range);
            let part = byte_at(&text, selected.start)..byte_at(&text, selected.end);
            let whole = part.is_empty();
            let part = if whole { 0..text.len() } else { part };
            let formula = text[part.clone()].trim_start_matches('=');
            let book = grid.delegate();
            let Some(rows) = book.workbook.evaluate(book.sheet, at, formula) else {
                return true;
            };
            let given = match &rows[..] {
                [row] if row.len() == 1 => match (&row[0], whole) {
                    // On its own it is typed as a value, and no formula.
                    (value @ Value::Text(_), true) => kernova_sheet::typed_text(value, "General"),
                    (value, _) => written(value),
                },
                rows => {
                    let rows: Vec<String> = rows
                        .iter()
                        .map(|row| row.iter().map(written).collect::<Vec<_>>().join(","))
                        .collect();
                    format!("{}{{{}}}", if whole { "=" } else { "" }, rows.join(";"))
                }
            };
            if text.len() - part.len() + given.len() > MOST_FORMULA {
                return true;
            }
            let place = units(&text[..part.start])..units(&text[..part.end]);
            grid.replace_text_in_range(Some(place), &given, window, cx);
            true
        })
    }

    /// Types `text` at the caret, or into the active cell.
    fn type_in(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            if grid.edit().read(cx).is_editing() {
                grid.replace_text_in_range(None, text, window, cx);
            } else {
                grid.begin_edit(Some(text.to_owned().into()), window, cx);
            }
        });
        cx.notify();
    }

    fn enter_moment(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.at_grid(window, cx) {
            return cx.propagate();
        }
        let text = kernova_sheet::format::format_number(now(), code);
        self.type_in(&text, window, cx);
    }

    fn enter_date(&mut self, _: &EnterDate, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_moment("yyyy/m/d", window, cx);
    }

    fn enter_time(&mut self, _: &EnterTime, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_moment("h:mm", window, cx);
    }

    /// Types what `of` finds in the cell above the active one.
    fn type_above(
        &mut self,
        of: impl Fn(&SheetGrid, CellRef) -> String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.at_grid(window, cx) {
            return cx.propagate();
        }
        let active = to_ref(self.grid.read(cx).selection().active());
        let Some(row) = active.row.checked_sub(1) else {
            return;
        };
        let text = of(self.sheet_grid(cx), CellRef::new(row, active.col));
        if !text.is_empty() {
            self.type_in(&text, window, cx);
        }
    }

    fn copy_formula_above(
        &mut self,
        _: &CopyFormulaAbove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.type_above(|book, at| book.workbook.typed(book.sheet, at), window, cx);
    }

    fn copy_value_above(
        &mut self,
        _: &CopyValueAbove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = |book: &SheetGrid, at: CellRef| {
            let value = book.workbook.value(book.sheet, at);
            let style = book.workbook.cell_style(book.sheet, at);
            let _dates = book.workbook.dates();
            match value {
                Value::Empty => String::new(),
                value => kernova_sheet::typed_text(&value, style.format_code()),
            }
        };
        self.type_above(value, window, cx);
    }

    fn insert_arguments(
        &mut self,
        _: &InsertArguments,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.grid.read(cx).edit();
        let edit = edit.read(cx);
        let text = edit.text(cx);
        let before = edit
            .caret(cx)
            .and_then(|caret| text.get(..caret.offset))
            .filter(|before| before.starts_with('='));
        let Some(before) = before else {
            return cx.propagate();
        };
        let open = before.ends_with('(');
        let name = if open {
            call_at_end(before).map(|(name, _)| name.to_uppercase())
        } else {
            let start = before
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_')))
                .map_or(0, |at| at + 1);
            Some(before[start..].to_uppercase())
        };
        let Some(help) = name.and_then(|name| function_help(&name)) else {
            return;
        };
        let arguments = help.syntax();
        let arguments = arguments
            .find('(')
            .map_or("()", |at| &arguments[at..])
            .replace(['[', ']', ' '], "");
        self.type_in(&arguments[usize::from(open)..], window, cx);
    }

    /// Ctrl+PageUp and Ctrl+PageDown: the sheet before or after, as the
    /// tabs stand; none past the last.
    fn step_sheet(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let book = self.sheet_grid(cx);
        let shown = book.sheet;
        let sheets: Vec<SheetId> = book
            .workbook
            .sheets()
            .iter()
            .filter(|sheet| !sheet.hidden())
            .map(|sheet| sheet.id())
            .collect();
        let at = sheets.iter().position(|sheet| *sheet == shown);
        let next = at.and_then(|at| if on { Some(at + 1) } else { at.checked_sub(1) });
        if let Some(sheet) = next.and_then(|at| sheets.get(at)) {
            self.select_sheet(*sheet, window, cx);
        }
    }

    fn previous_sheet(&mut self, _: &PreviousSheet, window: &mut Window, cx: &mut Context<Self>) {
        self.step_sheet(false, window, cx);
    }

    fn next_sheet(&mut self, _: &NextSheet, window: &mut Window, cx: &mut Context<Self>) {
        self.step_sheet(true, window, cx);
    }

    /// Shift+F11: a sheet before the one shown.
    fn insert_sheet(&mut self, _: &InsertSheet, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let book = self.sheet_grid(cx);
        let shown = book.sheet;
        let at = book.workbook.sheets().iter().position(|s| s.id() == shown);
        self.add_sheet_at(at, window, cx);
    }

    fn format_as(
        &mut self,
        code: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restyle_numbers(window, cx, move |style| {
            style.number_format = code.map(str::to_owned)
        });
    }

    /// Ctrl+Shift+*: the cells round the active one, as far as empty rows
    /// and columns.
    fn select_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let active = self.grid.read(cx).selection().active();
        let region = current_region(self.sheet_grid(cx).current_sheet(), to_ref(active));
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(
                GridSelection::whole(to_range(region)).with_active(active),
                cx,
            )
        });
    }

    /// Ctrl+A: the current region, and pressed again the whole sheet.
    fn select_region_or_all(
        &mut self,
        _: &SelectRegionOrAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let grid = self.grid.read(cx);
        let focused = self.grid.focus_handle(cx).is_focused(window);
        let selected = grid.selection();
        let active = selected.active();
        let region = current_region(self.sheet_grid(cx).current_sheet(), to_ref(active));
        let region = to_range(region);
        let alone = region.start == region.end;
        if !focused || alone || (selected.ranges().len() == 1 && selected.last() == region) {
            // The field selects its text, and the grid everything.
            return cx.propagate();
        }
        self.select_region(window, cx);
    }

    fn zoom_step(&mut self, by: f32, cx: &mut Context<Self>) {
        let percent = (self.grid.read(cx).zoom() * 100.0).round() + by;
        self.set_zoom(percent.clamp(super::LEAST_ZOOM, super::MOST_ZOOM), cx);
    }

    pub(super) fn key_actions(root: Div, cx: &mut Context<Self>) -> Div {
        fn format<A: Action>(
            root: Div,
            code: Option<&'static str>,
            cx: &mut Context<WorkbookWindow>,
        ) -> Div {
            root.on_action(
                cx.listener(move |this, _: &A, window, cx| this.format_as(code, window, cx)),
            )
        }
        let root = format::<FormatGeneral>(root, None, cx);
        let root = format::<FormatNumber>(root, Some(THOUSANDS), cx);
        let root = format::<FormatTime>(root, Some("h:mm AM/PM"), cx);
        let root = format::<FormatDate>(root, Some("d-mmm-yy"), cx);
        let root = format::<FormatCurrency>(root, Some("¥#,##0.00;[Red]¥-#,##0.00"), cx);
        let root = format::<FormatPercent>(root, Some(PERCENT), cx);
        let root = format::<FormatScientific>(root, Some("0.00E+00"), cx);
        root.on_action(cx.listener(Self::absolute_or_repeat))
            .on_action(cx.listener(Self::enter_date))
            .on_action(cx.listener(Self::enter_time))
            .on_action(cx.listener(Self::copy_formula_above))
            .on_action(cx.listener(Self::copy_value_above))
            .on_action(cx.listener(Self::insert_arguments))
            .on_action(cx.listener(Self::previous_sheet))
            .on_action(cx.listener(Self::next_sheet))
            .on_action(cx.listener(Self::insert_sheet))
            .on_action(cx.listener(|this, _: &OutlineBorder, window, cx| {
                this.apply_border(BorderPreset::Outside, window, cx)
            }))
            .on_action(cx.listener(|this, _: &RemoveBorders, window, cx| {
                this.apply_border(BorderPreset::None, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SelectRegion, window, cx| this.select_region(window, cx)),
            )
            .on_action(cx.listener(Self::select_region_or_all))
            .on_action(cx.listener(|this, _: &ExpandFormulaBar, _, cx| {
                this.bar_expanded = !this.bar_expanded;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_step(15.0, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_step(-15.0, cx)))
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("f4", AbsoluteOrRepeat, context),
        KeyBinding::new("ctrl-;", EnterDate, context),
        KeyBinding::new("ctrl-'", CopyFormulaAbove, context),
        KeyBinding::new("ctrl-shift-a", InsertArguments, context),
        KeyBinding::new("ctrl-pageup", PreviousSheet, context),
        KeyBinding::new("ctrl-pagedown", NextSheet, context),
        KeyBinding::new("shift-f11", InsertSheet, context),
        KeyBinding::new("alt-shift-f1", InsertSheet, context),
        KeyBinding::new("ctrl-a", SelectRegionOrAll, context),
        KeyBinding::new("ctrl-shift-u", ExpandFormulaBar, context),
        KeyBinding::new("ctrl-alt-=", ZoomIn, context),
        KeyBinding::new("ctrl-alt--", ZoomOut, context),
    ]);
    // With Shift, some systems give the sign on the key and some the key
    // with Shift.
    macro_rules! shifted {
        ($($key:literal $sign:literal $action:expr;)*) => {
            cx.bind_keys([$(
                KeyBinding::new(concat!("ctrl-shift-", $key), $action, context),
                KeyBinding::new(concat!("ctrl-", $sign), $action, context),
            )*]);
        };
    }
    shifted! {
        ";" ":" EnterTime;
        "'" "\"" CopyValueAbove;
        "`" "~" FormatGeneral;
        "1" "!" FormatNumber;
        "2" "@" FormatTime;
        "3" "#" FormatDate;
        "4" "$" FormatCurrency;
        "5" "%" FormatPercent;
        "6" "^" FormatScientific;
        "7" "&" OutlineBorder;
        "-" "_" RemoveBorders;
        "8" "*" SelectRegion;
        "9" "(" super::lines::UnhideRows;
        "0" ")" super::lines::UnhideColumns;
    }
}
