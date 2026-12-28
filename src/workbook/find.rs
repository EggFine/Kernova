//! 查找和替换 (Ctrl+F, Ctrl+H) as a bar over the sheet, with Excel's
//! choices (区分大小写, 单元格匹配, 范围, 查找范围) and 查找全部; and 定位
//! (F5, Ctrl+G) with its 定位条件.

use super::WorkbookWindow;
use super::grid::{to_cell, to_cell_range};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::{Cell, CellContent, CellRange, CellRef, Sheet, SheetId, Value, Workbook};
use neo_ui::grid::GridSelection;
use neo_ui::{Button, Dialog, DialogFooter, Input, Segmented, Toast, field, fields};
use std::borrow::Cow;

actions!(
    kernova_workbook_find,
    [Find, Replace, FindNext, FindPrevious, CloseFind, GoTo]
);

/// The key context of the find bar, for closing it with Escape.
pub(super) const CONTEXT: &str = "WorkbookFind";

/// The most cells 查找全部 lists.
const MOST_LISTED: usize = 500;

/// The most ranges 定位条件 selects.
const MOST_RANGES: usize = 10_000;

/// Whether the bar shows the replace field too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindMode {
    Find,
    Replace,
}

/// What a search looks for, and where.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Query {
    pub text: String,
    pub match_case: bool,
    /// The whole cell, not a part of it (单元格匹配).
    pub whole_cell: bool,
    /// Every sheet (范围: 工作簿), not only the one shown.
    pub workbook: bool,
    /// What the cells show (查找范围: 值), not what was typed into them
    /// (公式).
    pub values: bool,
}

/// A cell found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub sheet: SheetId,
    pub at: CellRef,
}

/// The bar's fields; they keep their text while it is closed.
pub(super) struct FindBar {
    pub(super) query: Entity<InputState>,
    pub(super) replacement: Entity<InputState>,
    mode: Option<FindMode>,
    match_case: bool,
    whole_cell: bool,
    workbook: bool,
    values: bool,
    /// The cells that match, in the order Excel steps through them.
    pub(super) found: Vec<Found>,
    /// What 查找全部 listed, until the query changes.
    pub(super) listed: Option<Listed>,
    _subscriptions: Vec<Subscription>,
}

/// A snapshot of the visible rows, independent of later navigation.
pub(super) struct Listed {
    pub(super) total: usize,
    rows: Vec<Found>,
}

impl Listed {
    fn new(found: &[Found]) -> Self {
        Self {
            total: found.len(),
            rows: found[..found.len().min(MOST_LISTED)].to_vec(),
        }
    }
}

impl FindBar {
    pub(super) fn new(window: &mut Window, cx: &mut Context<WorkbookWindow>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("查找内容"));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("替换为"));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, WorkbookWindow::on_query_event),
            cx.subscribe_in(&replacement, window, WorkbookWindow::on_replacement_event),
        ];
        FindBar {
            query,
            replacement,
            mode: None,
            match_case: false,
            whole_cell: false,
            workbook: false,
            values: false,
            found: Vec::new(),
            listed: None,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.mode.is_some()
    }
}

/// What a cell is to a search: what was typed into it, a formula with its
/// `=`, or what it shows.
fn searched_text<'a>(
    workbook: &Workbook,
    sheet: SheetId,
    at: CellRef,
    cell: &'a Cell,
    values: bool,
) -> Cow<'a, str> {
    if values {
        return Cow::Owned(workbook.display(sheet, at));
    }
    match &cell.content {
        CellContent::Value(Value::Text(text)) => Cow::Borrowed(text),
        _ => Cow::Owned(workbook.typed(sheet, at)),
    }
}

/// What is typed into a cell for its text to become `new`: text that is no
/// number for the `'` before it, such as `001`, stays text.
fn retyped(workbook: &Workbook, sheet: SheetId, at: CellRef, cell: &Cell, new: String) -> String {
    let marked = matches!(&cell.content, CellContent::Value(Value::Text(text))
        if workbook.typed(sheet, at) != *text);
    if marked && !new.is_empty() {
        format!("'{new}")
    } else {
        new
    }
}

/// Prepare the case-insensitive needle once for the entire search or
/// replacement. Retain the original spelling for Unicode fallback.
struct Pattern<'a> {
    query: &'a Query,
    needle: Cow<'a, str>,
}

impl Query {
    fn pattern(&self) -> Pattern<'_> {
        let needle = if self.match_case {
            Cow::Borrowed(self.text.as_str())
        } else {
            Cow::Owned(self.text.to_lowercase())
        };
        Pattern {
            query: self,
            needle,
        }
    }
}

impl Pattern<'_> {
    fn matches(&self, text: &str) -> bool {
        if self.needle.is_empty() {
            return false;
        }
        let lower;
        let haystack = if self.query.match_case {
            text
        } else {
            lower = text.to_lowercase();
            &lower
        };
        if self.query.whole_cell {
            haystack == self.needle
        } else {
            haystack.contains(self.needle.as_ref())
        }
    }

    fn replaced(&self, text: &str, with: &str) -> String {
        if self.query.whole_cell {
            return with.to_owned();
        }
        let exact = || text.replace(&self.query.text, with);
        if self.query.match_case {
            return exact();
        }
        let lower = text.to_lowercase();
        // A change of byte length or boundaries makes offsets in the
        // lowercase string unsafe to apply to the original.
        if lower.len() != text.len() {
            return exact();
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for (start, matched) in lower.match_indices(self.needle.as_ref()) {
            let end = start + matched.len();
            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                return exact();
            }
            out.push_str(&text[last..start]);
            out.push_str(with);
            last = end;
        }
        out.push_str(&text[last..]);
        out
    }
}

/// The cells that match, sheet by sheet and row by row, as Excel's 按行
/// search steps through them.
pub(super) fn find_all(workbook: &Workbook, shown: SheetId, query: &Query) -> Vec<Found> {
    let mut found = Vec::new();
    if query.text.is_empty() {
        return found;
    }
    let pattern = query.pattern();
    let mut search = |sheet: &Sheet| {
        for (at, cell) in sheet.cells() {
            if cell.content != CellContent::Value(Value::Empty)
                && pattern.matches(&searched_text(workbook, sheet.id(), at, cell, query.values))
            {
                found.push(Found {
                    sheet: sheet.id(),
                    at,
                });
            }
        }
    };
    if query.workbook {
        for sheet in workbook.sheets().iter().filter(|s| !s.hidden()) {
            search(sheet);
        }
    } else if let Some(sheet) = workbook.sheet(shown) {
        search(sheet);
    }
    found
}

/// The match after (or before) the cell `from` on `sheet`, going round.
pub(super) fn step(
    found: &[Found],
    order: &[SheetId],
    sheet: SheetId,
    from: CellRef,
    forward: bool,
) -> Option<Found> {
    let key = |f: &Found| {
        (
            order
                .iter()
                .position(|s| *s == f.sheet)
                .unwrap_or(usize::MAX),
            f.at,
        )
    };
    let here = (
        order.iter().position(|s| *s == sheet).unwrap_or(usize::MAX),
        from,
    );
    if forward {
        found
            .iter()
            .find(|f| key(f) > here)
            .or_else(|| found.first())
            .copied()
    } else {
        found
            .iter()
            .rev()
            .find(|f| key(f) < here)
            .or_else(|| found.last())
            .copied()
    }
}

/// What 定位条件 selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Special {
    /// 空值: empty cells.
    Blanks,
    /// 常量: cells with a value typed in.
    Constants,
    /// 公式.
    Formulas,
    /// 当前区域: the block of filled cells round the active cell.
    CurrentRegion,
    /// 最后一个单元格: the bottom right of what the sheet uses.
    LastCell,
}

const SPECIALS: [(Special, &str); 5] = [
    (Special::Blanks, "空值"),
    (Special::Constants, "常量"),
    (Special::Formulas, "公式"),
    (Special::CurrentRegion, "当前区域"),
    (Special::LastCell, "最后一个单元格"),
];

/// The cells two ranges share.
fn overlap(a: &CellRange, b: &CellRange) -> Option<CellRange> {
    a.intersects(b).then(|| {
        CellRange::new(
            CellRef::new(a.start.row.max(b.start.row), a.start.col.max(b.start.col)),
            CellRef::new(a.end.row.min(b.end.row), a.end.col.min(b.end.col)),
        )
    })
}

fn filled(sheet: &Sheet, at: CellRef) -> bool {
    sheet
        .cell(at)
        .is_some_and(|cell| cell.content != CellContent::Value(Value::Empty))
}

/// The block round `at` that filled cells reach, diagonals too, as
/// Ctrl+Shift+* takes it.
pub(super) fn current_region(sheet: &Sheet, at: CellRef) -> CellRange {
    let mut range = CellRange::cell(at);
    let Some(used) = sheet.used_range() else {
        return range;
    };
    let around = |start: u32, end: u32| start.saturating_sub(1)..=end + 1;
    loop {
        let before = range;
        // Each way as far as it goes before the other is looked at again:
        // a long list would otherwise be gone through once for every row.
        let row_filled = |row: u32| {
            let mut cols = around(before.start.col, before.end.col);
            cols.any(|col| filled(sheet, CellRef::new(row, col)))
        };
        while range.start.row > 0 && row_filled(range.start.row - 1) {
            range.start.row -= 1;
        }
        while range.end.row < used.end.row && row_filled(range.end.row + 1) {
            range.end.row += 1;
        }
        let rows = (range.start.row, range.end.row);
        let col_filled = |col: u32| {
            let mut rows = around(rows.0, rows.1);
            rows.any(|row| filled(sheet, CellRef::new(row, col)))
        };
        while range.start.col > 0 && col_filled(range.start.col - 1) {
            range.start.col -= 1;
        }
        while range.end.col < used.end.col && col_filled(range.end.col + 1) {
            range.end.col += 1;
        }
        if range == before {
            return range;
        }
    }
}

/// The cells 定位条件 picks in `within` (the used range when only one
/// cell is selected), as ranges: runs along each row, joined down where
/// they line up.
pub(super) fn special_cells(
    sheet: &Sheet,
    within: &[CellRange],
    active: CellRef,
    special: Special,
) -> Vec<CellRange> {
    match special {
        Special::CurrentRegion => return vec![current_region(sheet, active)],
        Special::LastCell => {
            let end = sheet.used_range().map_or(CellRef::new(0, 0), |r| r.end);
            return vec![CellRange::cell(end)];
        }
        _ => {}
    }
    let picked = |at: CellRef| -> bool {
        match (special, sheet.cell(at).map(|c| &c.content)) {
            (Special::Blanks, None | Some(CellContent::Value(Value::Empty))) => true,
            (Special::Constants, Some(CellContent::Value(value))) => !value.is_empty(),
            (Special::Formulas, Some(CellContent::Formula { .. })) => true,
            _ => false,
        }
    };
    let mut cells: Vec<CellRef> = Vec::new();
    for range in within {
        let Some(used) = sheet.used_range() else {
            break;
        };
        // Past the used range every cell is empty: blanks are looked for
        // only inside it, as Excel does.
        let Some(range) = overlap(range, &used) else {
            continue;
        };
        if special == Special::Blanks {
            cells.extend(range.iter().filter(|at| picked(*at)));
        } else {
            cells.extend(
                sheet
                    .cells_in(range)
                    .map(|(at, _)| at)
                    .filter(|at| picked(*at)),
            );
        }
    }
    cells.sort();
    cells.dedup();
    let mut runs: Vec<CellRange> = Vec::new();
    for at in cells {
        match runs.last_mut() {
            Some(run) if run.end.row == at.row && run.end.col + 1 == at.col => run.end.col = at.col,
            _ => runs.push(CellRange::cell(at)),
        }
    }
    // Runs over the same columns in rows one after another join.
    let mut joined: Vec<CellRange> = Vec::new();
    for run in runs {
        match joined.iter_mut().rev().find(|j| {
            j.start.col == run.start.col
                && j.end.col == run.end.col
                && j.end.row + 1 == run.start.row
        }) {
            Some(block) => block.end.row = run.end.row,
            None => joined.push(run),
        }
        if joined.len() > MOST_RANGES {
            break;
        }
    }
    joined
}

impl WorkbookWindow {
    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(FindMode::Find, window, cx);
    }

    fn replace(&mut self, _: &Replace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(FindMode::Replace, window, cx);
    }

    /// Opens the bar, its query selected so that typing replaces it.
    pub(super) fn open_find(
        &mut self,
        mode: FindMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        self.find.mode = Some(mode);
        self.find.query.update(cx, |query, cx| {
            query.focus(window, cx);
            query.select_all(window, cx);
        });
        self.refresh_found(cx);
        cx.notify();
    }

    fn close_find(&mut self, _: &CloseFind, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.mode.take().is_none() {
            cx.propagate();
            return;
        }
        self.find.listed = None;
        self.focus_grid(window, cx);
        cx.notify();
    }

    fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.step_found(true, window, cx);
    }

    fn find_previous(&mut self, _: &FindPrevious, window: &mut Window, cx: &mut Context<Self>) {
        self.step_found(false, window, cx);
    }

    /// What the bar now looks for. Replacing looks at what was typed, as
    /// Excel's 替换 does.
    pub(super) fn query(&self, cx: &App) -> Query {
        Query {
            text: self.find.query.read(cx).value().to_string(),
            match_case: self.find.match_case,
            whole_cell: self.find.whole_cell,
            workbook: self.find.workbook,
            values: self.find.values && self.find.mode != Some(FindMode::Replace),
        }
    }

    /// Searches again, after the query, a choice or the cells changed.
    pub(super) fn refresh_found(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let book = self.sheet_grid(cx);
        self.find.found = find_all(&book.workbook, book.sheet, &query);
    }

    fn sheet_order(&self, cx: &App) -> Vec<SheetId> {
        self.sheet_grid(cx)
            .workbook
            .sheets()
            .iter()
            .map(Sheet::id)
            .collect()
    }

    /// Selects the next or previous cell that matches, opening the bar if
    /// it is closed.
    fn step_found(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.mode.is_none() {
            self.open_find(FindMode::Find, window, cx);
        }
        self.refresh_found(cx);
        let (sheet, active) = self.active_place(cx);
        let order = self.sheet_order(cx);
        if let Some(found) = step(&self.find.found, &order, sheet, active, forward) {
            self.show_found(found, window, cx);
        }
        cx.notify();
    }

    fn active_place(&self, cx: &App) -> (SheetId, CellRef) {
        let grid = self.grid.read(cx);
        (
            grid.delegate().sheet,
            super::grid::to_ref(grid.selection().active()),
        )
    }

    /// Shows a cell found, on its sheet, the focus staying in the bar as
    /// it stays in Excel's dialog.
    pub(super) fn show_found(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        if !self.select_sheet(found.sheet, window, cx) {
            return;
        }
        let at = to_cell(found.at);
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(GridSelection::cell(at), cx)
        });
        if self.find.is_open() {
            self.find
                .query
                .update(cx, |query, cx| query.focus(window, cx));
        }
    }

    /// 查找全部: lists every cell that matches.
    fn list_found(&mut self, cx: &mut Context<Self>) {
        self.refresh_found(cx);
        self.find.listed = Some(Listed::new(&self.find.found));
        cx.notify();
    }

    /// 替换: the active cell, if it matches, then the next match.
    pub(super) fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let pattern = query.pattern();
        let with = self.find.replacement.read(cx).value().to_string();
        let (sheet, active) = self.active_place(cx);
        let book = self.sheet_grid(cx);
        let typed = book
            .workbook
            .sheet(sheet)
            .and_then(|s| s.cell(active))
            .and_then(|cell| {
                let text = searched_text(&book.workbook, sheet, active, cell, false);
                let new = pattern
                    .matches(&text)
                    .then(|| pattern.replaced(&text, &with))?;
                Some(retyped(&book.workbook, sheet, active, cell, new))
            });
        if let Some(new) = typed {
            let result = self.grid.update(cx, |grid, cx| {
                let result = grid
                    .delegate_mut()
                    .edit(|tx| tx.set_input(sheet, active, &new));
                cx.notify();
                result
            });
            if let Err(error) = result {
                self.notify(
                    Toast::error(error.to_string()).title("无法替换"),
                    window,
                    cx,
                );
                return;
            }
        }
        self.step_found(true, window, cx);
    }

    /// 全部替换: every cell that matches, in one edit.
    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let pattern = query.pattern();
        let with = self.find.replacement.read(cx).value().to_string();
        self.refresh_found(cx);
        let book = self.sheet_grid(cx);
        let changes: Vec<(SheetId, CellRef, String)> = self
            .find
            .found
            .iter()
            .filter_map(|found| {
                let cell = book.workbook.sheet(found.sheet)?.cell(found.at)?;
                let text = searched_text(&book.workbook, found.sheet, found.at, cell, false);
                let new = pattern.replaced(&text, &with);
                let new = retyped(&book.workbook, found.sheet, found.at, cell, new);
                Some((found.sheet, found.at, new))
            })
            .collect();
        if changes.is_empty() {
            self.notify(Toast::info("没有找到要替换的内容。"), window, cx);
            return;
        }
        let count = changes.len();
        let result = self.grid.update(cx, |grid, cx| {
            let result = grid.delegate_mut().edit(|tx| {
                for (sheet, at, text) in &changes {
                    tx.set_input(*sheet, *at, text)?;
                }
                Ok(())
            });
            cx.notify();
            result
        });
        match result {
            Ok(()) => self.notify(
                Toast::info(format!("全部完成。完成 {count} 处替换。")),
                window,
                cx,
            ),
            Err(error) => self.notify(
                Toast::error(error.to_string()).title("无法替换"),
                window,
                cx,
            ),
        }
        self.refresh_found(cx);
        self.find.listed = None;
        cx.notify();
    }

    fn on_query_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.find.listed = None;
                self.refresh_found(cx);
                cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => self.step_found(!shift, window, cx),
            _ => {}
        }
    }

    fn on_replacement_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::PressEnter { secondary, .. } = event {
            if *secondary {
                self.replace_all(window, cx);
            } else {
                self.replace_one(window, cx);
            }
        }
    }

    fn set_find_choice(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut FindBar)) {
        change(&mut self.find);
        self.find.listed = None;
        self.refresh_found(cx);
        cx.notify();
    }

    // ----- 定位 --------------------------------------------------------------

    fn go_to_dialog(&mut self, _: &GoTo, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_go_to(window, cx);
    }

    /// 定位: a reference to go to, such as B3, B3:D7 or 汇总!A1.
    pub(super) fn ask_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let form = cx.new(|cx| GoToForm {
            input: cx
                .new(|cx| InputState::new(window, cx).placeholder("例如 B3、B3:D7 或 汇总!A1")),
            error: None,
        });
        let input = form.read(cx).input.clone();
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let text = form.read(cx).input.read(cx).value().to_string();
                    let result = book
                        .update(cx, |this, cx| this.go_to_reference(&text, window, cx))
                        .unwrap_or(Ok(()));
                    match result {
                        Ok(()) => true,
                        Err(error) => {
                            form.update(cx, |form, cx| {
                                form.error = Some(error);
                                cx.notify();
                            });
                            false
                        }
                    }
                }
            };
            let ok = {
                let apply = apply.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            let special = {
                let book = book.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    let _ = book.update(cx, |this, cx| this.ask_go_to_special(window, cx));
                }
            };
            dialog
                .title("定位")
                .w(px(380.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("go-to-special")
                                .label("定位条件…")
                                .on_click(special),
                        )
                        .cancel("cancel-go-to")
                        .child(
                            Button::new("apply-go-to")
                                .primary()
                                .label("确定")
                                .on_click(ok),
                        ),
                )
        });
    }

    /// Goes to a reference, on another sheet when it names one.
    pub(super) fn go_to_reference(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let text = text.trim();
        let wrong = || SharedString::from(format!("“{text}”不是有效的引用。"));
        let (sheet, place) = match text.rsplit_once('!') {
            Some((name, place)) => {
                let name = name.trim_matches('\'');
                let sheet = self
                    .sheet_grid(cx)
                    .workbook
                    .sheet_by_name(name)
                    .filter(|sheet| !sheet.hidden())
                    .map(Sheet::id)
                    .ok_or_else(wrong)?;
                (Some(sheet), place)
            }
            None => (None, text),
        };
        let range = place
            .parse::<CellRange>()
            .ok()
            .or_else(|| place.parse::<CellRef>().ok().map(CellRange::cell))
            .ok_or_else(wrong)?;
        if let Some(sheet) = sheet
            && !self.select_sheet(sheet, window, cx)
        {
            return Ok(());
        }
        let (start, end) = (to_cell(range.start), to_cell(range.end));
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(GridSelection::range(start, end), cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
        Ok(())
    }

    /// 定位条件: empty cells, constants, formulas, the current region or
    /// the last cell.
    pub(super) fn ask_go_to_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let form = cx.new(|_| SpecialForm {
            special: Special::Constants,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let special = form.read(cx).special;
                    let _ = book.update(cx, |this, cx| this.go_to_special(special, window, cx));
                    true
                }
            };
            let ok = {
                let apply = apply.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            dialog
                .title("定位条件")
                .w(px(460.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-go-to-special").child(
                        Button::new("apply-go-to-special")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    pub(super) fn go_to_special(
        &mut self,
        special: Special,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (ranges, active) = {
            let selection = self.grid.read(cx).selection();
            let ranges: Vec<CellRange> = selection
                .ranges()
                .iter()
                .map(|range| to_cell_range(*range))
                .collect();
            (ranges, super::grid::to_ref(selection.active()))
        };
        let sheet = self.sheet_grid(cx).current_sheet();
        let within = if ranges.len() == 1 && ranges[0].len() == 1 {
            sheet.used_range().into_iter().collect()
        } else {
            ranges
        };
        let picked = special_cells(sheet, &within, active, special);
        let Some((first, rest)) = picked.split_first() else {
            self.notify(Toast::info("未找到单元格。"), window, cx);
            return;
        };
        let earlier: Vec<_> = rest
            .iter()
            .map(|range| super::grid::to_range(*range))
            .collect();
        let first = super::grid::to_range(*first);
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(
                GridSelection::range(first.start, first.end).with_earlier(earlier),
                cx,
            )
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    // ----- Rendering -------------------------------------------------------

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mode = self.find.mode?;
        let count = self.find.found.len();
        let query_empty = self.find.query.read(cx).value().is_empty();
        let (sheet, active) = self.active_place(cx);
        let current = self
            .find
            .found
            .iter()
            .position(|f| f.sheet == sheet && f.at == active);
        let shown = match (query_empty, count, current) {
            (true, _, _) => String::new(),
            (false, 0, _) => "无结果".into(),
            (false, _, Some(at)) => format!("{}/{count}", at + 1),
            (false, _, None) => format!("{count} 个"),
        };
        let muted = cx.theme().muted_foreground;
        let toggle = |id: &'static str, label: &'static str, on: bool, change: fn(&mut FindBar)| {
            Button::new(id)
                .ghost()
                .small()
                .label(label)
                .selected(on)
                .on_click(cx.listener(move |this, _, _, cx| this.set_find_choice(cx, change)))
        };
        let row = h_flex()
            .flex_wrap()
            .gap_1()
            .child(
                div().flex_none().w(px(240.)).child(
                    Input::new(&self.find.query)
                        .small()
                        .suffix(div().text_xs().text_color(muted).child(shown)),
                ),
            )
            .child(
                Button::new("previous-found")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .accessibility_label("查找上一个")
                    .tooltip("查找上一个 (Shift+Enter)")
                    .disabled(count == 0)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.step_found(false, window, cx)),
                    ),
            )
            .child(
                Button::new("next-found")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .accessibility_label("查找下一个")
                    .tooltip("查找下一个 (Enter)")
                    .disabled(count == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.step_found(true, window, cx))),
            )
            .child(
                Button::new("find-all")
                    .ghost()
                    .small()
                    .label("查找全部")
                    .disabled(count == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.list_found(cx))),
            )
            .child(
                Button::new("match-case")
                    .ghost()
                    .small()
                    .icon(IconName::CaseSensitive)
                    .accessibility_label("区分大小写")
                    .tooltip("区分大小写")
                    .selected(self.find.match_case)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_find_choice(cx, |find| find.match_case = !find.match_case)
                    })),
            )
            .child(toggle(
                "whole-cell",
                "单元格匹配",
                self.find.whole_cell,
                |find| find.whole_cell = !find.whole_cell,
            ))
            .child(
                Segmented::new("find-within")
                    .small()
                    .child("工作表")
                    .child("工作簿")
                    .selected_index(usize::from(self.find.workbook))
                    .on_click(cx.listener(|this, at: &usize, _, cx| {
                        let workbook = *at == 1;
                        this.set_find_choice(cx, |find| find.workbook = workbook)
                    })),
            )
            .when(mode == FindMode::Find, |row| {
                row.child(
                    Segmented::new("find-in")
                        .small()
                        .child("公式")
                        .child("值")
                        .selected_index(usize::from(self.find.values))
                        .on_click(cx.listener(|this, at: &usize, _, cx| {
                            let values = *at == 1;
                            this.set_find_choice(cx, |find| find.values = values)
                        })),
                )
                .child(
                    Button::new("show-replace")
                        .ghost()
                        .small()
                        .label("替换")
                        .tooltip("替换 (Ctrl+H)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_find(FindMode::Replace, window, cx)
                        })),
                )
            })
            .when(mode == FindMode::Replace, |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(px(200.))
                        .child(Input::new(&self.find.replacement).small()),
                )
                .child(
                    Button::new("replace-one")
                        .small()
                        .label("替换")
                        .tooltip("替换选中的格子，再找下一个 (Enter)")
                        .disabled(count == 0)
                        .on_click(cx.listener(|this, _, window, cx| this.replace_one(window, cx))),
                )
                .child(
                    Button::new("replace-all")
                        .small()
                        .label("全部替换")
                        .tooltip("全部替换 (Ctrl+Enter)")
                        .disabled(count == 0)
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("close-find")
                    .ghost()
                    .small()
                    .icon(gpui_kit::component::IconName::Close)
                    .accessibility_label("关闭查找")
                    .tooltip("关闭 (Esc)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_find(&CloseFind, window, cx)),
                    ),
            );
        let listed = self
            .find
            .listed
            .as_ref()
            .map(|listed| self.found_list(listed, cx));
        Some(
            v_flex()
                .id("find-bar")
                .key_context(CONTEXT)
                .flex_none()
                .px_2()
                .py_1()
                .gap_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .on_action(cx.listener(Self::close_find))
                .child(row)
                .children(listed)
                .into_any_element(),
        )
    }

    /// 查找全部's list: each cell's sheet, place, value and formula; a
    /// click goes to it.
    fn found_list(&self, listed: &Listed, cx: &mut Context<Self>) -> AnyElement {
        let book = self.sheet_grid(cx);
        let muted = cx.theme().muted_foreground;
        let mut said = format!("{} 个单元格被找到", listed.total);
        if listed.total > MOST_LISTED {
            said.push_str(&format!("，只列出前 {MOST_LISTED} 个"));
        }
        let rows: Vec<AnyElement> = listed
            .rows
            .iter()
            .enumerate()
            .map(|(i, found)| {
                let sheet = book
                    .workbook
                    .sheet(found.sheet)
                    .map(|s| s.name().to_owned())
                    .unwrap_or_default();
                let value = book.workbook.display(found.sheet, found.at);
                let formula = book
                    .workbook
                    .sheet(found.sheet)
                    .and_then(|s| s.cell(found.at))
                    .and_then(|c| c.formula_text())
                    .map(|f| format!("={f}"))
                    .unwrap_or_default();
                let found = *found;
                h_flex()
                    .id(("found", i))
                    .gap_3()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|row| row.bg(cx.theme().accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_found(found, window, cx);
                        cx.notify();
                    }))
                    .child(div().w(px(90.)).truncate().child(sheet))
                    .child(div().w(px(70.)).child(found.at.to_string()))
                    .child(div().w(px(160.)).truncate().child(value))
                    .child(div().flex_1().truncate().text_color(muted).child(formula))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_0p5()
            .child(
                h_flex()
                    .gap_3()
                    .px_2()
                    .text_xs()
                    .text_color(muted)
                    .child(div().w(px(90.)).child("工作表"))
                    .child(div().w(px(70.)).child("单元格"))
                    .child(div().w(px(160.)).child("值"))
                    .child(div().flex_1().child("公式")),
            )
            .child(
                div()
                    .id("found-list")
                    .max_h(px(150.))
                    .overflow_y_scroll()
                    .child(v_flex().children(rows)),
            )
            .child(div().px_2().text_xs().text_color(muted).child(said))
            .into_any_element()
    }

    pub(super) fn find_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::go_to_dialog))
    }
}

struct GoToForm {
    input: Entity<InputState>,
    error: Option<SharedString>,
}

impl Render for GoToForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .child(field().label("引用位置").child(Input::new(&self.input)))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

struct SpecialForm {
    special: Special,
}

impl Render for SpecialForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let chosen = SPECIALS
            .iter()
            .position(|(special, _)| *special == self.special)
            .unwrap_or(0);
        fields().child(
            field().label("选择").child(
                SPECIALS
                    .iter()
                    .fold(
                        Segmented::new("go-to-special-kind"),
                        |choices, (_, label)| choices.child(*label),
                    )
                    .selected_index(chosen)
                    .on_click(move |at, _, cx| {
                        let _ = form.update(cx, |form, cx| {
                            form.special = SPECIALS[*at].0;
                            cx.notify();
                        });
                    }),
            ),
        )
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new(key("cmd-f", "ctrl-f"), Find, context),
        KeyBinding::new(key("cmd-alt-f", "ctrl-h"), Replace, context),
        KeyBinding::new("shift-f4", FindNext, context),
        KeyBinding::new(key("cmd-g", "ctrl-g"), GoTo, context),
        KeyBinding::new("f5", GoTo, context),
        KeyBinding::new("escape", CloseFind, Some(CONTEXT)),
    ]);
}

#[cfg(test)]
mod rules {
    use super::*;
    use kernova_sheet::Origin;

    fn query(text: &str) -> Query {
        Query {
            text: text.into(),
            ..Query::default()
        }
    }

    #[::core::prelude::v1::test]
    fn matches_follow_case_and_whole_cell() {
        assert!(query("apple").pattern().matches("Apple pie"));
        let cased = Query {
            match_case: true,
            ..query("apple")
        };
        assert!(!cased.pattern().matches("Apple pie"));
        let whole = Query {
            whole_cell: true,
            ..query("apple")
        };
        assert!(!whole.pattern().matches("Apple pie"));
        assert!(whole.pattern().matches("APPLE"));
        assert!(!query("").pattern().matches("anything"));
    }

    #[::core::prelude::v1::test]
    fn replacing_keeps_what_does_not_match() {
        assert_eq!(
            query("apple").pattern().replaced("苹果 apple APPLE", "梨"),
            "苹果 梨 梨"
        );
        let cased = Query {
            match_case: true,
            ..query("apple")
        };
        assert_eq!(
            cased.pattern().replaced("apple APPLE", "pear"),
            "pear APPLE"
        );
        let whole = Query {
            whole_cell: true,
            ..query("x")
        };
        assert_eq!(whole.pattern().replaced("X", "y"), "y");
    }

    #[::core::prelude::v1::test]
    fn listing_is_bounded_but_navigation_and_replacement_keep_all_matches() {
        let mut wb = Workbook::new();
        let id = wb.active();
        wb.edit(Origin::User, |tx| {
            for row in 0..MOST_LISTED as u32 + 3 {
                tx.set_input(id, CellRef::new(row, 0), "'001")?;
            }
            Ok(())
        })
        .unwrap();
        let found = find_all(&wb, id, &query("00"));
        let listed = Listed::new(&found);
        assert_eq!(listed.total, MOST_LISTED + 3);
        assert_eq!(listed.rows, found[..MOST_LISTED]);
        let end = found.last().unwrap().at;
        let cell = wb.sheet(id).unwrap().cell(end).unwrap();
        let text = searched_text(&wb, id, end, cell, false);
        assert!(matches!(text, Cow::Borrowed("001")));
        let new = query("00").pattern().replaced(&text, "02");
        assert_eq!(retyped(&wb, id, end, cell, new), "'021");
    }

    #[::core::prelude::v1::test]
    fn replacement_falls_back_to_original_case_if_lowercase_offsets_change() {
        let query = query("i");
        let pattern = query.pattern();
        assert!(pattern.matches("İ"));
        assert_eq!(pattern.replaced("İ i I", "x"), "İ x I");
    }

    fn workbook() -> (Workbook, SheetId, SheetId) {
        let mut wb = Workbook::new();
        let first = wb.sheets()[0].id();
        let (second, _) = wb
            .edit(Origin::User, |tx| {
                tx.set_input(first, "A1".parse().unwrap(), "苹果")?;
                tx.set_input(first, "B2".parse().unwrap(), "=A1&\"派\"")?;
                tx.set_input(first, "C1".parse().unwrap(), "1200")?;
                let second = tx.add_sheet(Some("汇总"), None)?;
                tx.set_input(second, "A3".parse().unwrap(), "苹果树")?;
                Ok(second)
            })
            .unwrap();
        (wb, first, second)
    }

    #[::core::prelude::v1::test]
    fn the_search_goes_row_by_row_and_round() {
        let (wb, first, second) = workbook();
        let at = |s: &str| s.parse::<CellRef>().unwrap();
        // 公式: the formula's text, which says A1, not 苹果.
        let found = find_all(&wb, first, &query("苹果"));
        assert_eq!(
            found,
            [Found {
                sheet: first,
                at: at("A1")
            }]
        );
        // 值: what the cells show.
        let shown = Query {
            values: true,
            ..query("苹果")
        };
        assert_eq!(find_all(&wb, first, &shown).len(), 2);
        let everywhere = Query {
            workbook: true,
            ..shown
        };
        let found = find_all(&wb, first, &everywhere);
        assert_eq!(found.len(), 3);
        let order = [first, second];
        assert_eq!(
            step(&found, &order, first, at("A1"), true),
            Some(Found {
                sheet: first,
                at: at("B2")
            })
        );
        assert_eq!(
            step(&found, &order, second, at("A3"), true),
            Some(Found {
                sheet: first,
                at: at("A1")
            }),
            "it goes round"
        );
        assert_eq!(
            step(&found, &order, first, at("A1"), false),
            Some(Found {
                sheet: second,
                at: at("A3")
            })
        );
    }

    #[::core::prelude::v1::test]
    fn go_to_special_picks_blanks_constants_formulas_and_regions() {
        let (wb, first, _) = workbook();
        let sheet = wb.sheet(first).unwrap();
        let range = |s: &str| s.parse::<CellRange>().unwrap();
        let used = [sheet.used_range().unwrap()];
        let a1 = "A1".parse().unwrap();
        assert_eq!(
            special_cells(sheet, &used, a1, Special::Formulas),
            [range("B2")]
        );
        assert_eq!(
            special_cells(sheet, &used, a1, Special::Constants),
            [range("A1"), range("C1")]
        );
        assert_eq!(
            special_cells(sheet, &used, a1, Special::Blanks),
            [range("B1"), range("A2"), range("C2")]
        );
        // B2 touches A1 and C1 across the corners.
        assert_eq!(
            special_cells(sheet, &used, a1, Special::CurrentRegion),
            [range("A1:C2")]
        );
        assert_eq!(
            special_cells(sheet, &used, a1, Special::LastCell),
            [range("C2")]
        );
    }
}
