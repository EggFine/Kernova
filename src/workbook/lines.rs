//! Rows and columns, as Excel's menus and keys handle them: inserting and
//! deleting them (Ctrl++ and Ctrl+-), hiding and unhiding them (Ctrl+9,
//! Ctrl+0, Ctrl+Shift+9 and Ctrl+Shift+0), the 行高 and 列宽 dialogs, the
//! right-click menus of the cells and the headers, and widening a column
//! when a number format makes its numbers too wide for it.

use super::WorkbookWindow;
use super::grid::{self, FIT_ROOM, column_chars, column_pixels, to_cell_range};
use super::ribbon::Restyle;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::{
    CellRange, CellRef, CellStyle, DEFAULT_COLUMN_WIDTH, DEFAULT_ROW_HEIGHT, MAX_COLS,
    MAX_COLUMN_WIDTH, MAX_ROW_HEIGHT, MAX_ROWS, Value,
};
use neo_ui::grid::{CopyCells, CutCells, GridHit, PasteCells};
use neo_ui::{Button, Dialog, DialogFooter, Input, MenuItem, PointMenu, Toast, field, fields};
use std::rc::Rc;

actions!(
    kernova_workbook_lines,
    [
        InsertCells,
        DeleteCells,
        HideRows,
        HideColumns,
        UnhideRows,
        UnhideColumns
    ]
);

/// The most rows or columns one hide or unhide takes, so that a whole
/// sheet selected does not stall the window.
const MOST_LINES: u32 = 100_000;

/// Rows or columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Axis {
    Rows,
    Columns,
}

impl Axis {
    fn name(self) -> &'static str {
        match self {
            Axis::Rows => "行",
            Axis::Columns => "列",
        }
    }
}

/// The spans of lines the selection covers along `axis`, joined where they
/// touch or overlap, first to last.
fn spans(ranges: &[CellRange], axis: Axis) -> Vec<(u32, u32)> {
    let mut spans: Vec<(u32, u32)> = ranges
        .iter()
        .map(|range| match axis {
            Axis::Rows => (range.start.row, range.end.row),
            Axis::Columns => (range.start.col, range.end.col),
        })
        .collect();
    spans.sort_unstable();
    let mut joined: Vec<(u32, u32)> = Vec::new();
    for (start, end) in spans {
        match joined.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ => joined.push((start, end)),
        }
    }
    joined
}

/// Whether every range is whole rows, or whole columns.
fn whole(ranges: &[CellRange], axis: Axis) -> bool {
    !ranges.is_empty()
        && ranges.iter().all(|range| match axis {
            Axis::Rows => range.start.col == 0 && range.end.col == MAX_COLS - 1,
            Axis::Columns => range.start.row == 0 && range.end.row == MAX_ROWS - 1,
        })
}

impl WorkbookWindow {
    fn ranges(&self, cx: &App) -> Vec<CellRange> {
        self.grid
            .read(cx)
            .selection()
            .ranges()
            .iter()
            .map(|range| to_cell_range(*range))
            .collect()
    }

    /// Ctrl++ and 插入: rows above whole rows selected, columns left of
    /// whole columns; for cells, it asks which, as Excel's 插入 does.
    fn insert_cells(&mut self, _: &InsertCells, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_or_delete(true, window, cx);
    }

    /// Ctrl+- and 删除, the same way.
    fn delete_cells(&mut self, _: &DeleteCells, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_or_delete(false, window, cx);
    }

    fn insert_or_delete(&mut self, insert: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let ranges = self.ranges(cx);
        if whole(&ranges, Axis::Rows) {
            self.shift_lines(Axis::Rows, insert, window, cx);
        } else if whole(&ranges, Axis::Columns) {
            self.shift_lines(Axis::Columns, insert, window, cx);
        } else {
            let verb = if insert { "插入" } else { "删除" };
            self.ask(
                super::Asked {
                    title: format!("{verb}整行还是整列？"),
                    detail: vec![format!(
                        "Kernova 还不能只移动选中的格子，会{verb}选区所在的整行或整列。"
                    )],
                    answers: &[
                        ("整行", super::Answer::Primary),
                        ("整列", super::Answer::Normal),
                        ("取消", super::Answer::Normal),
                    ],
                    escape: 2,
                },
                window,
                cx,
                move |this, answer, window, cx| match answer {
                    0 => this.shift_lines(Axis::Rows, insert, window, cx),
                    1 => this.shift_lines(Axis::Columns, insert, window, cx),
                    _ => this.focus_grid(window, cx),
                },
            );
        }
    }

    /// Inserts as many rows (or columns) as the selection covers, before
    /// each span of it, or deletes them, as one edit; formulas follow.
    pub(super) fn shift_lines(
        &mut self,
        axis: Axis,
        insert: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spans = spans(&self.ranges(cx), axis);
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let mut whole = spans.iter().map(|&(start, end)| {
                if insert {
                    return book.parts_arrays(axis, start);
                }
                let last = CellRef::new(kernova_sheet::MAX_ROWS - 1, kernova_sheet::MAX_COLS - 1);
                let lines = match axis {
                    Axis::Rows => {
                        CellRange::new(CellRef::new(start, 0), CellRef::new(end, last.col))
                    }
                    Axis::Columns => {
                        CellRange::new(CellRef::new(0, start), CellRef::new(last.row, end))
                    }
                };
                book.keeps_arrays(sheet, &[lines])
            });
            whole.try_for_each(|kept| kept)?;
            drop(whole);
            let result = book.edit(|tx| {
                // From the last span back, so that each keeps its place.
                for (start, end) in spans.iter().rev() {
                    let count = end - start + 1;
                    match (axis, insert) {
                        (Axis::Rows, true) => tx.insert_rows(sheet, *start, count)?,
                        (Axis::Rows, false) => tx.delete_rows(sheet, *start, count)?,
                        (Axis::Columns, true) => tx.insert_columns(sheet, *start, count)?,
                        (Axis::Columns, false) => tx.delete_columns(sheet, *start, count)?,
                    }
                }
                Ok(())
            });
            cx.notify();
            result
        });
        if let Err(error) = result {
            let title = if insert {
                "无法插入"
            } else {
                "无法删除"
            };
            self.notify(Toast::error(error.to_string()).title(title), window, cx);
        } else {
            self.done(cx, move |this, window, cx| {
                this.shift_lines(axis, insert, window, cx)
            });
        }
        self.focus_grid(window, cx);
        cx.notify();
    }

    fn hide_rows(&mut self, _: &HideRows, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_lines(Axis::Rows, true, window, cx);
    }

    fn hide_columns(&mut self, _: &HideColumns, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_lines(Axis::Columns, true, window, cx);
    }

    fn unhide_rows(&mut self, _: &UnhideRows, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_lines(Axis::Rows, false, window, cx);
    }

    fn unhide_columns(&mut self, _: &UnhideColumns, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_lines(Axis::Columns, false, window, cx);
    }

    /// Hides the selection's rows or columns (a size of 0, as the workbook
    /// keeps them), or shows the hidden ones among them again at the
    /// default size.
    pub(super) fn hide_lines(
        &mut self,
        axis: Axis,
        hide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let spans = spans(&self.ranges(cx), axis);
        let lines: u32 = spans.iter().map(|(start, end)| end - start + 1).sum();
        if hide && lines > MOST_LINES {
            let message = format!("一次最多隐藏 {MOST_LINES} {}。", axis.name());
            self.notify(Toast::warning(message), window, cx);
            return;
        }
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let hidden: Vec<u32> = {
                let props = book.current_sheet().props();
                let sizes = match axis {
                    Axis::Rows => &props.rows,
                    Axis::Columns => &props.columns,
                };
                spans
                    .iter()
                    .flat_map(|(start, end)| sizes.range(*start..=*end))
                    .filter(|(_, size)| **size <= 0.0)
                    .map(|(line, _)| *line)
                    .collect()
            };
            let _ = book.edit(|tx| {
                if hide {
                    for (start, end) in &spans {
                        for line in *start..=*end {
                            match axis {
                                Axis::Rows => tx.set_row_height(sheet, line, Some(0.0))?,
                                Axis::Columns => tx.set_column_width(sheet, line, Some(0.0))?,
                            }
                        }
                    }
                } else {
                    for line in &hidden {
                        match axis {
                            Axis::Rows => tx.set_row_height(sheet, *line, None)?,
                            Axis::Columns => tx.set_column_width(sheet, *line, None)?,
                        }
                    }
                }
                Ok(())
            });
            cx.notify();
        });
        self.done(cx, move |this, window, cx| {
            this.hide_lines(axis, hide, window, cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// Sets the selection's rows to `points` high, or its columns to
    /// `chars` wide, as one edit.
    pub(super) fn set_line_size(
        &mut self,
        axis: Axis,
        size: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spans = spans(&self.ranges(cx), axis);
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for (start, end) in &spans {
                    for line in *start..=(*end).min(start.saturating_add(MOST_LINES - 1)) {
                        match axis {
                            Axis::Rows => tx.set_row_height(sheet, line, Some(size))?,
                            Axis::Columns => tx.set_column_width(sheet, line, Some(size))?,
                        }
                    }
                }
                Ok(())
            });
            cx.notify();
        });
        self.done(cx, move |this, window, cx| {
            this.set_line_size(axis, size, window, cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// The 行高 or 列宽 dialog, with the active cell's row height in points
    /// or column width in characters, as Excel's.
    pub(super) fn ask_line_size(
        &mut self,
        axis: Axis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.before_dialog(window, cx);
        let active = grid::to_ref(self.grid.read(cx).selection().active());
        let props = self.sheet_grid(cx).current_sheet().props();
        let (title, label, now, most) = match axis {
            Axis::Rows => (
                "行高",
                "行高（磅）",
                props
                    .rows
                    .get(&active.row)
                    .copied()
                    .unwrap_or(DEFAULT_ROW_HEIGHT),
                MAX_ROW_HEIGHT,
            ),
            Axis::Columns => (
                "列宽",
                "列宽（字符）",
                props
                    .columns
                    .get(&active.col)
                    .copied()
                    .unwrap_or(DEFAULT_COLUMN_WIDTH),
                MAX_COLUMN_WIDTH,
            ),
        };
        let form = cx.new(|cx| SizeForm {
            label,
            input: cx.new(|cx| InputState::new(window, cx).default_value(number_text(now))),
            most,
            error: None,
        });
        let input = form.read(cx).input.clone();
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some(size) = form.update(cx, |form, cx| form.validated(cx)) else {
                        return false;
                    };
                    let _ = book.update(cx, |this, cx| this.set_line_size(axis, size, window, cx));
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
                .title(title)
                .w(px(320.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-line-size").child(
                        Button::new("apply-line-size")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// Fits each selected column to what it holds, as a double click on
    /// its header edge does.
    pub(super) fn fit_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spans = spans(&self.ranges(cx), Axis::Columns);
        let widths: Vec<(u32, f64)> = spans
            .iter()
            .flat_map(|(start, end)| *start..=(*end).min(start.saturating_add(255)))
            .map(|col| {
                let pixels = self
                    .sheet_grid(cx)
                    .widest_in(col, None, window, cx)
                    .map_or_else(
                        || column_pixels(DEFAULT_COLUMN_WIDTH),
                        |width| (width + FIT_ROOM).ceil(),
                    );
                (col, column_chars(pixels).min(MAX_COLUMN_WIDTH))
            })
            .collect();
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for (col, width) in &widths {
                    tx.set_column_width(sheet, *col, Some(*width))?;
                }
                Ok(())
            });
            cx.notify();
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// Restyles the selection with a number format, as [`Self::restyle`]
    /// does, and in the same edit widens each column whose numbers would
    /// no longer fit it, as Excel's buttons do, instead of showing #s.
    pub(super) fn restyle_numbers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut CellStyle) + 'static,
    ) {
        self.restyle_numbers_with(&(Rc::new(f) as Restyle), window, cx);
    }

    fn restyle_numbers_with(&mut self, f: &Restyle, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let ranges = self.ranges(cx);
        let book = self.sheet_grid(cx);
        let sheet = book.current_sheet();
        let props = sheet.props();
        let mut widths: Vec<(u32, f64)> = Vec::new();
        for (col, rows) in ranges.iter().flat_map(|range| {
            (range.start.col..=range.end.col.min(range.start.col + 255))
                .map(move |col| (col, range.start.row..=range.end.row))
        }) {
            let now = props
                .columns
                .get(&col)
                .copied()
                .unwrap_or(DEFAULT_COLUMN_WIDTH);
            if now <= 0.0 {
                continue;
            }
            let cells = CellRange::new(
                CellRef::new(*rows.start(), col),
                CellRef::new(*rows.end(), col),
            );
            let mut widest = (0f32, String::new(), CellStyle::default());
            for (_, cell) in sheet.cells_in(cells) {
                if !matches!(cell.computed(), Value::Number(_)) {
                    continue;
                }
                let mut style = book.workbook.style(cell.style).clone();
                f(&mut style);
                let _dates = book.workbook.dates();
                let text =
                    kernova_sheet::format::format_value(cell.computed(), style.format_code());
                let about = book.letters.about(&book.workbook, &text, &style, cx);
                let about = about.unwrap_or(text.len() as f32);
                if about > widest.0 {
                    widest = (about, text, style);
                }
            }
            let (_, text, style) = &widest;
            let widest = book.letters.width(window, &book.workbook, text, style);
            let needed = (widest + FIT_ROOM).ceil();
            if widest > 0. && needed > column_pixels(now) {
                let chars = column_chars(needed).min(MAX_COLUMN_WIDTH);
                match widths.iter_mut().find(|(at, _)| *at == col) {
                    Some((_, width)) => *width = width.max(chars),
                    None => widths.push((col, chars)),
                }
            }
        }
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for range in &ranges {
                    tx.update_style(sheet, *range, |style| f(style))?;
                }
                for (col, width) in &widths {
                    tx.set_column_width(sheet, *col, Some(*width))?;
                }
                Ok(())
            });
            cx.notify();
        });
        let again = f.clone();
        self.done(cx, move |this, window, cx| {
            this.restyle_numbers_with(&again, window, cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// The right-click menu, Shift+F10 or the Menu key: a cell's, or a
    /// column's or a row's when its header was clicked, as Excel's.
    pub(super) fn open_context_menu(
        &mut self,
        hit: GridHit,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let book = cx.entity().downgrade();
        let grid = self.grid.clone();
        let builder = move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
            let command = |label: &'static str,
                           run: fn(
                &mut WorkbookWindow,
                &mut Window,
                &mut Context<WorkbookWindow>,
            )| {
                let book = book.clone();
                MenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = book.update(cx, |this, cx| run(this, window, cx));
                })
            };
            let send = |label: &'static str, action: fn() -> Box<dyn Action>| {
                let grid = grid.clone();
                MenuItem::new(label).on_click(move |_, window, cx| {
                    let focus = grid.focus_handle(cx);
                    window.focus(&focus, cx);
                    focus.dispatch_action(action().as_ref(), window, cx);
                })
            };
            let menu = menu
                .item(send("剪切 (Ctrl+X)", || Box::new(CutCells)))
                .item(send("复制 (Ctrl+C)", || Box::new(CopyCells)))
                .item(send("粘贴 (Ctrl+V)", || Box::new(PasteCells)))
                .item(command("选择性粘贴…", |this, window, cx| {
                    this.ask_paste_special(window, cx)
                }))
                .separator();
            match hit {
                GridHit::ColumnHeader(_) => menu
                    .item(command("插入", |this, window, cx| {
                        this.shift_lines(Axis::Columns, true, window, cx)
                    }))
                    .item(command("删除", |this, window, cx| {
                        this.shift_lines(Axis::Columns, false, window, cx)
                    }))
                    .item(command("清除内容", |this, window, cx| {
                        this.clear_cells(super::ribbon::Clear::Contents, window, cx)
                    }))
                    .separator()
                    .item(command("列宽…", |this, window, cx| {
                        this.ask_line_size(Axis::Columns, window, cx)
                    }))
                    .item(command("自动调整列宽", |this, window, cx| {
                        this.fit_columns(window, cx)
                    }))
                    .item(command("隐藏 (Ctrl+0)", |this, window, cx| {
                        this.hide_lines(Axis::Columns, true, window, cx)
                    }))
                    .item(command("取消隐藏", |this, window, cx| {
                        this.hide_lines(Axis::Columns, false, window, cx)
                    })),
                GridHit::RowHeader(_) => menu
                    .item(command("插入", |this, window, cx| {
                        this.shift_lines(Axis::Rows, true, window, cx)
                    }))
                    .item(command("删除", |this, window, cx| {
                        this.shift_lines(Axis::Rows, false, window, cx)
                    }))
                    .item(command("清除内容", |this, window, cx| {
                        this.clear_cells(super::ribbon::Clear::Contents, window, cx)
                    }))
                    .separator()
                    .item(command("行高…", |this, window, cx| {
                        this.ask_line_size(Axis::Rows, window, cx)
                    }))
                    .item(command("隐藏 (Ctrl+9)", |this, window, cx| {
                        this.hide_lines(Axis::Rows, true, window, cx)
                    }))
                    .item(command("取消隐藏", |this, window, cx| {
                        this.hide_lines(Axis::Rows, false, window, cx)
                    })),
                // A cell, a button in one, or the corner.
                _ => {
                    let filter_menu = {
                        let book = book.clone();
                        move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
                            let command = |label: &'static str,
                                           run: fn(
                                &mut WorkbookWindow,
                                &mut Window,
                                &mut Context<WorkbookWindow>,
                            )| {
                                let book = book.clone();
                                MenuItem::new(label).on_click(move |_, window, cx| {
                                    let _ = book.update(cx, |this, cx| run(this, window, cx));
                                })
                            };
                            menu.item(command(
                                "按所选单元格的值筛选",
                                |this, window, cx| this.filter_by_active_value(window, cx),
                            ))
                            .item(command("清除筛选", |this, window, cx| {
                                this.clear_filter(window, cx)
                            }))
                            .item(command("重新应用", |this, window, cx| {
                                this.reapply_filter(window, cx)
                            }))
                        }
                    };
                    let sort_menu = {
                        let book = book.clone();
                        move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
                            let command = |label: &'static str,
                                           run: fn(
                                &mut WorkbookWindow,
                                &mut Window,
                                &mut Context<WorkbookWindow>,
                            )| {
                                let book = book.clone();
                                MenuItem::new(label).on_click(move |_, window, cx| {
                                    let _ = book.update(cx, |this, cx| run(this, window, cx));
                                })
                            };
                            menu.item(command("升序", |this, window, cx| {
                                this.sort_quick(false, window, cx)
                            }))
                            .item(command("降序", |this, window, cx| {
                                this.sort_quick(true, window, cx)
                            }))
                            .item(command("自定义排序…", |this, window, cx| {
                                this.ask_sort(window, cx)
                            }))
                        }
                    };
                    menu.item(command("插入… (Ctrl++)", |this, window, cx| {
                        this.insert_cells(&InsertCells, window, cx)
                    }))
                    .item(command("删除… (Ctrl+-)", |this, window, cx| {
                        this.delete_cells(&DeleteCells, window, cx)
                    }))
                    .item(command("清除内容", |this, window, cx| {
                        this.clear_cells(super::ribbon::Clear::Contents, window, cx)
                    }))
                    .separator()
                    .submenu("筛选", filter_menu)
                    .submenu("排序", sort_menu)
                }
            }
        };
        self.context_menu = Some(PointMenu::open(
            at,
            window,
            cx,
            builder,
            |this, window, cx| {
                this.context_menu = None;
                this.focus_grid(window, cx);
                cx.notify();
            },
        ));
        cx.notify();
    }

    /// The root's actions for rows and columns.
    pub(super) fn line_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::insert_cells))
            .on_action(cx.listener(Self::delete_cells))
            .on_action(cx.listener(Self::hide_rows))
            .on_action(cx.listener(Self::hide_columns))
            .on_action(cx.listener(Self::unhide_rows))
            .on_action(cx.listener(Self::unhide_columns))
    }
}

/// A size as the dialog writes it: 15, or 8.43.
fn number_text(size: f64) -> String {
    let text = format!("{size:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The 行高 or 列宽 dialog's field.
struct SizeForm {
    label: &'static str,
    input: Entity<InputState>,
    most: f64,
    error: Option<SharedString>,
}

impl SizeForm {
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<f64> {
        let text = self.input.read(cx).value().trim().to_owned();
        match text.parse::<f64>() {
            Ok(size) if size.is_finite() && (0.0..=self.most).contains(&size) => {
                self.error = None;
                cx.notify();
                Some(size)
            }
            _ => {
                self.error = Some(format!("请输入 0 到 {} 之间的数。", self.most).into());
                cx.notify();
                None
            }
        }
    }
}

impl Render for SizeForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .child(field().label(self.label).child(Input::new(&self.input)))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        // Excel's Ctrl++ and Ctrl+-, with the plus as typed with Shift.
        KeyBinding::new("ctrl-shift-=", InsertCells, context),
        KeyBinding::new("ctrl-+", InsertCells, context),
        KeyBinding::new("ctrl--", DeleteCells, context),
        KeyBinding::new("ctrl-9", HideRows, context),
        KeyBinding::new("ctrl-0", HideColumns, context),
    ]);
}

#[cfg(test)]
mod rules {
    use super::*;
    use kernova_sheet::CellRef;

    fn range(r0: u32, c0: u32, r1: u32, c1: u32) -> CellRange {
        CellRange::new(CellRef::new(r0, c0), CellRef::new(r1, c1))
    }

    #[::core::prelude::v1::test]
    fn spans_join_where_they_touch() {
        let ranges = [
            range(5, 0, 6, 0),
            range(1, 0, 2, 0),
            range(3, 0, 3, 0),
            range(9, 0, 9, 0),
        ];
        assert_eq!(spans(&ranges, Axis::Rows), [(1, 3), (5, 6), (9, 9)]);
        assert_eq!(spans(&ranges, Axis::Columns), [(0, 0)]);
    }

    #[::core::prelude::v1::test]
    fn whole_lines_are_told_apart_from_cells() {
        assert!(whole(&[range(2, 0, 3, MAX_COLS - 1)], Axis::Rows));
        assert!(!whole(&[range(2, 0, 3, 5)], Axis::Rows));
        assert!(whole(&[range(0, 1, MAX_ROWS - 1, 1)], Axis::Columns));
        assert!(!whole(&[], Axis::Columns));
        assert_eq!(number_text(15.0), "15");
        assert_eq!(number_text(8.43), "8.43");
        assert_eq!(number_text(12.5), "12.5");
    }
}
