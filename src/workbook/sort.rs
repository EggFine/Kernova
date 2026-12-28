//! 排序和筛选, as Excel has them: 升序 and 降序 by the active cell's
//! column, the 排序 dialog with its levels, 筛选 over the data round the
//! selection with each column's list of values or 自定义自动筛选, 清除
//! and 重新应用.

use super::find::current_region;
use super::grid::{to_cell_range, to_ref};
use super::{Answer, Asked, WorkbookWindow};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::{
    CellRange, CellRef, ColumnFilter, Condition, FilterOp, SheetId, SortKey, SortOptions, Value,
    Workbook, column_name, compare_values,
};
use neo_ui::grid::GridSelection;
use neo_ui::ribbon::{RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, DropdownMenu as _, Input, MenuItem, Segmented, Select,
    SelectOption, SelectSize, Toast, field, fields,
};
use std::rc::Rc;

actions!(kernova_workbook_sort, [ToggleFilter, ColumnFilterMenu]);

/// The most values a column's list shows, as Excel's 10,000.
const MOST_LISTED: usize = 10_000;

/// Whether the first row of `range` reads as headings, as Excel guesses
/// for 数据包含标题: text over cells that are not text, or headings set
/// apart by bold or a fill.
pub(super) fn guess_headings(workbook: &Workbook, sheet: SheetId, range: CellRange) -> bool {
    if range.rows() < 2 {
        return false;
    }
    let top = range.start.row;
    let mut text = false;
    let mut apart = false;
    for col in range.start.col..=range.end.col {
        let (head, below) = (CellRef::new(top, col), CellRef::new(top + 1, col));
        match workbook.value(sheet, head) {
            Value::Text(_) => text = true,
            Value::Empty => continue,
            _ => return false,
        }
        if !matches!(workbook.value(sheet, below), Value::Text(_) | Value::Empty) {
            apart = true;
        }
        let (a, b) = (
            workbook.cell_style(sheet, head),
            workbook.cell_style(sheet, below),
        );
        if a.bold != b.bold || a.fill != b.fill {
            apart = true;
        }
    }
    text && apart
}

impl WorkbookWindow {
    /// The sheet shown, the range the selection reaches, and the active
    /// cell: one cell reaches its current region, as in Excel.
    fn sort_target(&self, cx: &App) -> (SheetId, CellRange, CellRef) {
        let book = self.sheet_grid(cx);
        let selection = self.grid.read(cx).selection();
        let active = to_ref(selection.active());
        let range = to_cell_range(selection.last());
        let range = if range.len() == 1 {
            current_region(book.current_sheet(), active)
        } else {
            range
        };
        (book.sheet, range, active)
    }

    /// 升序 or 降序 by the active cell's column: in the 筛选 the active
    /// cell is in, or the data round the selection, its headings guessed.
    /// A selection with data next to it asks first whether to take that
    /// in too, as Excel's 排序提醒 does.
    pub(super) fn sort_quick(
        &mut self,
        descending: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let (sheet, range, active) = self.sort_target(cx);
        let book = self.sheet_grid(cx);
        let filter = book.current_sheet().props().filter.clone();
        if let Some(filter) = filter.filter(|filter| filter.range.contains(active)) {
            self.sort_range(filter.range, true, active.col, descending, window, cx);
            return;
        }
        let selected = to_cell_range(self.grid.read(cx).selection().last());
        let region = current_region(book.current_sheet(), selected.start);
        let wider = selected.len() > 1
            && region != selected
            && region.contains(selected.start)
            && region.contains(selected.end);
        if !wider {
            let header = guess_headings(&book.workbook, sheet, range);
            self.sort_range(range, header, active.col, descending, window, cx);
            return;
        }
        let asked = Asked {
            title: "排序提醒".into(),
            detail: vec![
                "Kernova 发现在选定区域旁边还有数据。该数据未被选择，将不参加排序。".into(),
                "给出排序依据".into(),
            ],
            answers: &[
                ("扩展选定区域", Answer::Primary),
                ("以当前选定区域排序", Answer::Normal),
                ("取消", Answer::Normal),
            ],
            escape: 2,
        };
        self.ask(asked, window, cx, move |this, answer, window, cx| {
            let range = match answer {
                0 => region,
                1 => selected,
                _ => return,
            };
            let header = guess_headings(&this.sheet_grid(cx).workbook, sheet, range);
            this.sort_range(range, header, active.col, descending, window, cx);
        });
    }

    fn sort_range(
        &mut self,
        range: CellRange,
        header: bool,
        col: u32,
        descending: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = SortOptions {
            keys: vec![SortKey {
                line: col,
                descending,
            }],
            header,
            ..SortOptions::default()
        };
        self.sort_with(range, options, window, cx);
    }

    /// Sorts `range` in one undoable edit, and selects it.
    pub(super) fn sort_with(
        &mut self,
        range: CellRange,
        options: SortOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if range.len() == 1
            && self
                .sheet_grid(cx)
                .current_sheet()
                .cell(range.start)
                .is_none()
        {
            self.notify(
                Toast::error("请在要排序的数据中选择一个单元格，或者选中要排序的区域。"),
                window,
                cx,
            );
            return;
        }
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let whole = book.sorts(range);
            let result = whole.and_then(|()| book.edit(|tx| tx.sort(sheet, range, &options)));
            if result.is_ok() {
                let start = super::grid::to_cell(range.start);
                let end = super::grid::to_cell(range.end);
                grid.set_selection(GridSelection::range(start, end).with_active(start), cx);
            }
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()), window, cx);
        }
        self.focus_grid(window, cx);
    }

    /// 排序: Excel's dialog, its levels starting from the active cell's
    /// column.
    pub(super) fn ask_sort(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let (sheet, range, active) = self.sort_target(cx);
        let book = self.sheet_grid(cx);
        let filter = book
            .current_sheet()
            .props()
            .filter
            .clone()
            .filter(|filter| filter.range.contains(active));
        let (range, header) = match filter {
            Some(filter) => (filter.range, true),
            None => (range, guess_headings(&book.workbook, sheet, range)),
        };
        let workbook = &book.workbook;
        let names = |by_rows: bool, header: bool| -> Rc<[SelectOption<u32>]> {
            let lines: Vec<u32> = if by_rows {
                (range.start.row..=range.end.row).collect()
            } else {
                (range.start.col..=range.end.col).collect()
            };
            lines
                .into_iter()
                .map(|line| {
                    let first = if by_rows {
                        CellRef::new(line, range.start.col)
                    } else {
                        CellRef::new(range.start.row, line)
                    };
                    let heading = workbook.display(sheet, first);
                    let label = if header && !heading.trim().is_empty() {
                        heading
                    } else if by_rows {
                        format!("行 {}", line + 1)
                    } else {
                        format!("列 {}", column_name(line))
                    };
                    SelectOption::new(line, label)
                })
                .collect()
        };
        let lists = [
            names(false, false),
            names(false, true),
            names(true, false),
            names(true, true),
        ];
        let form = cx.new(|_| SortForm {
            range,
            levels: vec![(Some(active.col), false)],
            header,
            case_sensitive: false,
            by_rows: false,
            lists,
            error: None,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some((range, options)) = form.update(cx, |form, cx| form.validated(cx))
                    else {
                        return false;
                    };
                    let _ = book.update(cx, |this, cx| this.sort_with(range, options, window, cx));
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
                .title("排序")
                .w(px(560.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-sort").child(
                        Button::new("apply-sort")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// 筛选 (Ctrl+Shift+L): on over the data round the selection, or off,
    /// showing every row again.
    pub(super) fn toggle_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let (sheet, range, _) = self.sort_target(cx);
        let on = self.sheet_grid(cx).current_sheet().props().filter.is_some();
        let empty = range.len() == 1
            && self
                .sheet_grid(cx)
                .current_sheet()
                .cell(range.start)
                .is_none();
        if !on && empty {
            self.notify(
                Toast::error("请在要筛选的数据中选择一个单元格，或者选中要筛选的区域。"),
                window,
                cx,
            );
            return;
        }
        let range = (!on).then_some(range);
        self.edit_filter(window, cx, move |tx| tx.set_auto_filter(sheet, range));
    }

    /// 清除: every condition off.
    pub(super) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.sheet_grid(cx).sheet;
        self.edit_filter(window, cx, move |tx| tx.clear_filter(sheet));
    }

    /// 重新应用: the conditions again over the cells as they are now.
    pub(super) fn reapply_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.sheet_grid(cx).sheet;
        self.edit_filter(window, cx, move |tx| tx.reapply_filter(sheet));
    }

    /// Sets a column's condition, or takes it off.
    pub(super) fn filter_column(
        &mut self,
        col: u32,
        condition: Option<ColumnFilter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheet = self.sheet_grid(cx).sheet;
        self.edit_filter(window, cx, move |tx| {
            tx.filter_column(sheet, col, condition)
        });
    }

    fn edit_filter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut kernova_sheet::Tx<'_>) -> Result<(), kernova_sheet::EditError>,
    ) {
        self.commit_typing(window, cx);
        let result = self.grid.update(cx, |grid, cx| {
            let result = grid.delegate_mut().edit(f);
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()), window, cx);
        }
        self.focus_grid(window, cx);
    }

    /// 按所选单元格的值筛选: 筛选 on if it is not, and the active cell's
    /// column showing only what that cell shows.
    pub(super) fn filter_by_active_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let (sheet, range, active) = self.sort_target(cx);
        let book = self.sheet_grid(cx);
        let shown = book.workbook.display(sheet, active);
        let filter = book.current_sheet().props().filter.clone();
        let on = filter.is_some_and(|filter| filter.range.contains(active));
        let condition = if shown.trim().is_empty() {
            ColumnFilter::Values {
                texts: Default::default(),
                blanks: true,
            }
        } else {
            ColumnFilter::Values {
                texts: [shown].into(),
                blanks: false,
            }
        };
        self.edit_filter(window, cx, move |tx| {
            if !on {
                tx.set_auto_filter(sheet, Some(range))?;
            }
            tx.filter_column(sheet, active.col, Some(condition))
        });
    }

    /// The column's list of values and its conditions, for the active
    /// cell's column of the 筛选 (Alt+↓ on its heading, as in Excel).
    pub(super) fn ask_column_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let book = self.sheet_grid(cx);
        let sheet = book.sheet;
        let active = to_ref(self.grid.read(cx).selection().active());
        let Some(filter) = book.current_sheet().props().filter.clone() else {
            self.notify(Toast::info("这张工作表还没有筛选。"), window, cx);
            return;
        };
        let col = active.col;
        if col < filter.range.start.col || col > filter.range.end.col {
            self.notify(Toast::info("请在筛选的区域里选一列。"), window, cx);
            return;
        }
        let workbook = &book.workbook;
        let heading = workbook.display(sheet, CellRef::new(filter.range.start.row, col));
        let heading = if heading.trim().is_empty() {
            format!("列 {}", column_name(col))
        } else {
            heading
        };
        // The values the other columns' conditions let through, in order.
        let mut values: Vec<(Value, String)> = Vec::new();
        let mut blanks = false;
        let mut seen = std::collections::HashSet::new();
        for row in filter.range.start.row + 1..=filter.range.end.row {
            let through = filter.columns.iter().all(|(other, condition)| {
                let at = CellRef::new(row, *other);
                *other == col
                    || condition.matches(&workbook.value(sheet, at), &workbook.display(sheet, at))
            });
            if !through {
                continue;
            }
            let at = CellRef::new(row, col);
            let shown = workbook.display(sheet, at);
            if shown.trim().is_empty() {
                blanks = true;
            } else if seen.insert(shown.clone()) && values.len() < MOST_LISTED {
                values.push((workbook.value(sheet, at), shown));
            }
        }
        values.sort_by(|(a, _), (b, _)| compare_values(a, b, false, false));
        let now = filter.columns.get(&col).cloned();
        let ticked = |text: &str| match &now {
            Some(ColumnFilter::Values { texts, .. }) => texts.contains(text),
            _ => true,
        };
        let items: Vec<(String, bool)> = values
            .into_iter()
            .map(|(_, shown)| {
                let on = ticked(&shown);
                (shown, on)
            })
            .collect();
        let ticked_blanks = match &now {
            Some(ColumnFilter::Values { blanks, .. }) => *blanks,
            _ => true,
        };
        let blanks = blanks.then_some(ticked_blanks);
        let (custom, first, second, and) = match &now {
            Some(ColumnFilter::Custom { first, second, and }) => {
                (true, Some(first.clone()), second.clone(), *and)
            }
            _ => (false, None, None, true),
        };
        let op_index = |condition: &Option<Condition>| {
            condition
                .as_ref()
                .and_then(|c| FilterOp::ALL.iter().position(|op| *op == c.op))
        };
        let value_of = |condition: &Option<Condition>| {
            condition
                .as_ref()
                .map(|c| c.value.clone())
                .unwrap_or_default()
        };
        let form = cx.new(|cx| ColumnFilterForm {
            items,
            blanks,
            search: cx.new(|cx| InputState::new(window, cx).placeholder("搜索")),
            custom,
            first_op: op_index(&first).unwrap_or(0),
            first_value: cx.new(|cx| InputState::new(window, cx).default_value(value_of(&first))),
            and,
            second_op: op_index(&second),
            second_value: cx.new(|cx| InputState::new(window, cx).default_value(value_of(&second))),
            error: None,
        });
        let book = cx.entity().downgrade();
        let range = filter.range;
        let filtered = now.is_some();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some(condition) = form.update(cx, |form, cx| form.validated(cx)) else {
                        return false;
                    };
                    let _ = book.update(cx, |this, cx| {
                        this.filter_column(col, condition, window, cx)
                    });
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
            let sort = |id: &'static str, label: &'static str, descending: bool| {
                let book = book.clone();
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(if descending {
                        IconName::ArrowDownZA
                    } else {
                        IconName::ArrowDownAZ
                    })
                    .label(label)
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let _ = book.update(cx, |this, cx| {
                            this.sort_range(range, true, col, descending, window, cx)
                        });
                    })
            };
            let clear = {
                let book = book.clone();
                Button::new("clear-column-filter")
                    .ghost()
                    .small()
                    .icon(IconName::FunnelX)
                    .label(format!("从“{heading}”中清除筛选"))
                    .disabled(!filtered)
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let _ =
                            book.update(cx, |this, cx| this.filter_column(col, None, window, cx));
                    })
            };
            dialog
                .title(format!("筛选：{heading}"))
                .w(px(420.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_1()
                                .child(sort("filter-sort-up", "升序", false))
                                .child(sort("filter-sort-down", "降序", true)),
                        )
                        .child(h_flex().child(clear))
                        .child(form.clone()),
                )
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-filter").child(
                        Button::new("apply-filter")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// The status bar's words for the sheet's 筛选, as Excel's: how many
    /// rows its conditions let through.
    pub(super) fn filter_status(&self, cx: &App) -> Option<String> {
        let filter = self
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .filter
            .as_ref()?;
        if !filter.is_filtering() {
            return None;
        }
        let total = filter.range.end.row - filter.range.start.row;
        let shown = total as usize - filter.hidden.len();
        Some(format!("在 {total} 条记录中找到 {shown} 个"))
    }

    /// 数据's group 排序和筛选.
    pub(super) fn data_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let filter = self.sheet_grid(cx).current_sheet().props().filter.clone();
        let (on, filtering) = (
            filter.is_some(),
            filter.as_ref().is_some_and(|filter| filter.is_filtering()),
        );
        let small = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .tooltip(tip)
        };
        let group = RibbonGroup::new("sort-filter", "排序和筛选")
            .icon(IconName::ArrowUpDown)
            .fold_order(1)
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            small(
                                "sort-up",
                                IconName::ArrowDownAZ,
                                "升序",
                                "升序：从最小到最大",
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.sort_quick(false, window, cx)
                                }),
                            ),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            small(
                                "sort-down",
                                IconName::ArrowDownZA,
                                "降序",
                                "降序：从最大到最小",
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.sort_quick(true, window, cx)
                                }),
                            ),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            small(
                                "sort-dialog",
                                IconName::ArrowUpDown,
                                "排序…",
                                "排序：按多个条件排序",
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.ask_sort(window, cx))),
                        ),
                    ),
            )
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            small(
                                "toggle-filter",
                                IconName::Funnel,
                                "筛选",
                                "筛选 (Ctrl+Shift+L)：在标题上筛选各列",
                            )
                            .selected(on)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_filter(window, cx)),
                            ),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            small(
                                "column-filter",
                                IconName::ListFilter,
                                "列筛选…",
                                "列筛选 (Alt+↓)：活动单元格所在列的值和条件",
                            )
                            .disabled(!on)
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.ask_column_filter(window, cx)
                                }),
                            ),
                        ),
                    )
                    .child(
                        ribbon_row()
                            .child(
                                small("clear-filter", IconName::FunnelX, "清除", "清除筛选条件")
                                    .disabled(!filtering)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_filter(window, cx)
                                    })),
                            )
                            .child(
                                small(
                                    "reapply-filter",
                                    IconName::RotateCw,
                                    "重新应用",
                                    "重新应用：按现在的数据再筛选一次",
                                )
                                .disabled(!on)
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.reapply_filter(window, cx),
                                )),
                            ),
                    ),
            );
        let analysis = RibbonGroup::new("analysis", "数据分析")
            .icon(IconName::Grid3x3)
            .child(
                neo_ui::ribbon::RibbonButton::new("pivot-table", IconName::Grid3x3, "数据透视表")
                    .tooltip("按所选区域中的行字段、列字段和值汇总到新工作表")
                    .on_click(cx.listener(|this, _, w, cx| this.ask_pivot(w, cx))),
            )
            .child(
                neo_ui::ribbon::RibbonButton::new("conditional", IconName::ListFilter, "条件格式")
                    .tooltip("按单元格值自动突出显示，或清除选区中的规则")
                    .on_click(cx.listener(|this, _, w, cx| this.ask_highlight(w, cx))),
            );
        let tools = RibbonGroup::new("data-tools", "数据工具")
            .icon(IconName::Grid3x3)
            .child(
                neo_ui::ribbon::RibbonButton::new("create-table", IconName::Grid3x3, "创建表格")
                    .tooltip("将带标题的区域转换为可按列名引用的表格")
                    .on_click(cx.listener(|this, _, w, cx| this.ask_table(w, cx))),
            )
            .child(
                neo_ui::ribbon::RibbonButton::new("cleanup", IconName::ListFilter, "清洗数据")
                    .tooltip("去除空格、转数字、分列或删除重复行")
                    .on_click(cx.listener(|this, _, w, cx| this.ask_cleanup(w, cx))),
            );
        vec![group, analysis, tools]
    }

    /// 开始's 排序和筛选 menu.
    pub(super) fn sort_filter_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let book = cx.entity().downgrade();
        let filtering = self
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .filter
            .as_ref()
            .is_some_and(|filter| filter.is_filtering());
        Button::new("sort-filter")
            .ghost()
            .compact()
            .icon(IconName::ArrowUpDown)
            .label("排序和筛选")
            .tooltip("排序和筛选：整理数据，便于分析")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str,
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
                menu.item(item("升序", |this, window, cx| {
                    this.sort_quick(false, window, cx)
                }))
                .item(item("降序", |this, window, cx| {
                    this.sort_quick(true, window, cx)
                }))
                .item(item("自定义排序…", |this, window, cx| {
                    this.ask_sort(window, cx)
                }))
                .separator()
                .item(item("筛选 (Ctrl+Shift+L)", |this, window, cx| {
                    this.toggle_filter(window, cx)
                }))
                .item(
                    item("清除", |this, window, cx| this.clear_filter(window, cx))
                        .disabled(!filtering),
                )
                .item(item("重新应用", |this, window, cx| {
                    this.reapply_filter(window, cx)
                }))
            })
    }

    fn toggle_filter_action(
        &mut self,
        _: &ToggleFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_filter(window, cx);
    }

    fn column_filter_action(
        &mut self,
        _: &ColumnFilterMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let book = self.sheet_grid(cx);
        let active = to_ref(self.grid.read(cx).selection().active());
        let on_heading = book
            .current_sheet()
            .props()
            .filter
            .as_ref()
            .is_some_and(|filter| {
                active.row == filter.range.start.row && filter.range.contains(active)
            });
        if on_heading {
            self.ask_column_filter(window, cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn sort_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::toggle_filter_action))
            .on_action(cx.listener(Self::column_filter_action))
    }
}

/// The 排序 dialog: its levels, each a line and a way, and its options.
struct SortForm {
    range: CellRange,
    levels: Vec<(Option<u32>, bool)>,
    header: bool,
    case_sensitive: bool,
    by_rows: bool,
    /// The lines to sort by, named: columns plain and with headings, then
    /// rows plain and with headings.
    lists: [Rc<[SelectOption<u32>]>; 4],
    error: Option<SharedString>,
}

impl SortForm {
    fn names(&self) -> &Rc<[SelectOption<u32>]> {
        &self.lists[usize::from(self.by_rows) * 2 + usize::from(self.header)]
    }

    fn name_of(&self, line: u32) -> String {
        self.names()
            .iter()
            .find(|option| *option.value() == line)
            .map_or_else(String::new, |option| option.label().to_string())
    }

    fn validated(&mut self, cx: &mut Context<Self>) -> Option<(CellRange, SortOptions)> {
        let mut keys: Vec<SortKey> = Vec::new();
        for (line, descending) in &self.levels {
            let Some(line) = *line else {
                self.error = Some("请为每个条件选择排序依据。".into());
                cx.notify();
                return None;
            };
            if keys.iter().any(|key| key.line == line) {
                self.error = Some(
                    format!(
                        "“{}”已被多次用于排序依据。请删除重复的排序条件，然后重试。",
                        self.name_of(line)
                    )
                    .into(),
                );
                cx.notify();
                return None;
            }
            keys.push(SortKey {
                line,
                descending: *descending,
            });
        }
        self.error = None;
        cx.notify();
        Some((
            self.range,
            SortOptions {
                keys,
                header: self.header,
                case_sensitive: self.case_sensitive,
                left_to_right: self.by_rows,
            },
        ))
    }
}

impl Render for SortForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let names = self.names().clone();
        let levels: Vec<Div> = self
            .levels
            .iter()
            .enumerate()
            .map(|(at, (line, descending))| {
                let pick = {
                    let form = form.clone();
                    Select::new(
                        ElementId::NamedInteger("sort-key".into(), at as u64),
                        names.clone(),
                    )
                    .size(SelectSize::Compact)
                    .selected(*line)
                    .accessibility_label(if at == 0 {
                        "主要关键字"
                    } else {
                        "次要关键字"
                    })
                    .on_change(move |line: &u32, _, cx| {
                        let _ = form.update(cx, |form, cx| {
                            form.levels[at].0 = Some(*line);
                            cx.notify();
                        });
                    })
                };
                let way = {
                    let form = form.clone();
                    Segmented::new(ElementId::NamedInteger("sort-order".into(), at as u64))
                        .small()
                        .child("升序")
                        .child("降序")
                        .selected_index(usize::from(*descending))
                        .on_click(move |index, _, cx| {
                            let _ = form.update(cx, |form, cx| {
                                form.levels[at].1 = *index == 1;
                                cx.notify();
                            });
                        })
                };
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(84.))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_sm()
                            .child(if at == 0 {
                                "主要关键字"
                            } else {
                                "次要关键字"
                            }),
                    )
                    .child(div().w(px(200.)).child(pick))
                    .child(way)
            })
            .collect();
        let add = {
            let form = form.clone();
            Button::new("add-sort-level")
                .small()
                .label("添加条件")
                .disabled(self.levels.len() >= 64)
                .on_click(move |_, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.levels.push((None, false));
                        cx.notify();
                    });
                })
        };
        let remove = {
            let form = form.clone();
            Button::new("remove-sort-level")
                .small()
                .label("删除条件")
                .disabled(self.levels.len() <= 1)
                .on_click(move |_, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.levels.pop();
                        cx.notify();
                    });
                })
        };
        let header = {
            let form = form.clone();
            Checkbox::new("sort-header")
                .label("数据包含标题")
                .checked(self.header)
                .on_click(move |on: &bool, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.header = *on;
                        cx.notify();
                    });
                })
        };
        let case = {
            let form = form.clone();
            Checkbox::new("sort-case")
                .label("区分大小写")
                .checked(self.case_sensitive)
                .on_click(move |on: &bool, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.case_sensitive = *on;
                        cx.notify();
                    });
                })
        };
        let direction = Segmented::new("sort-direction")
            .small()
            .child("按列排序")
            .child("按行排序")
            .selected_index(usize::from(self.by_rows))
            .on_click(move |index, _, cx| {
                let _ = form.update(cx, |form, cx| {
                    let by_rows = *index == 1;
                    if form.by_rows != by_rows {
                        form.by_rows = by_rows;
                        form.levels = vec![(None, false)];
                    }
                    cx.notify();
                });
            });
        fields()
            .child(
                field().child(
                    h_flex()
                        .gap_2()
                        .child(add)
                        .child(remove)
                        .child(div().flex_1())
                        .child(header),
                ),
            )
            .child(field().child(v_flex().gap_2().children(levels)))
            .child(
                field()
                    .label("选项")
                    .child(h_flex().gap_3().child(case).child(direction)),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

/// A column's list of values and its conditions, as Excel's filter menu
/// and its 自定义自动筛选 dialog.
struct ColumnFilterForm {
    /// Each value the column shows, and whether it is ticked.
    items: Vec<(String, bool)>,
    /// `(空白)` and whether it is ticked, where the column has blanks.
    blanks: Option<bool>,
    search: Entity<InputState>,
    /// 自定义 rather than the list.
    custom: bool,
    first_op: usize,
    first_value: Entity<InputState>,
    and: bool,
    /// The second condition's operator, if it has one.
    second_op: Option<usize>,
    second_value: Entity<InputState>,
    error: Option<SharedString>,
}

impl ColumnFilterForm {
    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn shown(&self, text: &str, query: &str) -> bool {
        query.is_empty() || text.to_lowercase().contains(query)
    }

    /// The condition chosen: `None` lets every row through.
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<Option<ColumnFilter>> {
        if self.custom {
            let first = Condition {
                op: FilterOp::ALL[self.first_op],
                value: self.first_value.read(cx).value().trim().to_owned(),
            };
            let second = self.second_op.map(|op| Condition {
                op: FilterOp::ALL[op],
                value: self.second_value.read(cx).value().trim().to_owned(),
            });
            self.error = None;
            cx.notify();
            return Some(Some(ColumnFilter::Custom {
                first,
                second,
                and: self.and,
            }));
        }
        let query = self.query(cx);
        let texts: std::collections::BTreeSet<String> = self
            .items
            .iter()
            .filter(|(text, on)| *on && self.shown(text, &query))
            .map(|(text, _)| text.clone())
            .collect();
        let blanks = query.is_empty() && self.blanks.unwrap_or(false);
        if texts.is_empty() && !blanks {
            self.error = Some("请至少选择一项。".into());
            cx.notify();
            return None;
        }
        self.error = None;
        cx.notify();
        let everything =
            query.is_empty() && texts.len() == self.items.len() && self.blanks.is_none_or(|on| on);
        Some((!everything).then_some(ColumnFilter::Values { texts, blanks }))
    }
}

impl Render for ColumnFilterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let mode = {
            let form = form.clone();
            Segmented::new("filter-mode")
                .small()
                .child("按值筛选")
                .child("自定义筛选")
                .selected_index(usize::from(self.custom))
                .on_click(move |index, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.custom = *index == 1;
                        cx.notify();
                    });
                })
        };
        let body = if self.custom {
            self.custom_body(cx)
        } else {
            self.values_body(cx)
        };
        fields().child(field().child(mode)).child(body).when_some(
            self.error.clone(),
            |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            },
        )
    }
}

impl ColumnFilterForm {
    fn values_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let form = cx.entity().downgrade();
        let query = self.query(cx);
        let shown: Vec<usize> = (0..self.items.len())
            .filter(|at| self.shown(&self.items[*at].0, &query))
            .collect();
        let all_on = shown.iter().all(|at| self.items[*at].1)
            && (!query.is_empty() || self.blanks.is_none_or(|on| on));
        let all = {
            let form = form.clone();
            let shown = shown.clone();
            Checkbox::new("filter-all")
                .label(if query.is_empty() {
                    "(全选)"
                } else {
                    "(选择所有搜索结果)"
                })
                .checked(all_on)
                .on_click(move |on: &bool, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        for at in &shown {
                            form.items[*at].1 = *on;
                        }
                        if form.query(cx).is_empty()
                            && let Some(blanks) = &mut form.blanks
                        {
                            *blanks = *on;
                        }
                        cx.notify();
                    });
                })
        };
        let rows: Vec<AnyElement> = shown
            .iter()
            .map(|at| {
                let at = *at;
                let form = form.clone();
                Checkbox::new(ElementId::NamedInteger("filter-item".into(), at as u64))
                    .label(self.items[at].0.clone())
                    .checked(self.items[at].1)
                    .on_click(move |on: &bool, _, cx| {
                        let _ = form.update(cx, |form, cx| {
                            form.items[at].1 = *on;
                            cx.notify();
                        });
                    })
                    .into_any_element()
            })
            .collect();
        let blanks = self.blanks.filter(|_| query.is_empty()).map(|on| {
            Checkbox::new("filter-blanks")
                .label("(空白)")
                .checked(on)
                .on_click(move |on: &bool, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.blanks = Some(*on);
                        cx.notify();
                    });
                })
        });
        v_flex()
            .gap_2()
            .child(Input::new(&self.search).accessibility_label("搜索"))
            .child(
                div()
                    .id("filter-items")
                    .h(px(220.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .p_2()
                    .child(v_flex().gap_1().child(all).children(rows).children(blanks)),
            )
            .into_any_element()
    }

    fn custom_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let form = cx.entity().downgrade();
        let ops: Rc<[SelectOption<usize>]> = FilterOp::ALL
            .iter()
            .enumerate()
            .map(|(at, op)| SelectOption::new(at, op.label()))
            .collect();
        let with_none: Rc<[SelectOption<usize>]> =
            std::iter::once(SelectOption::new(usize::MAX, "(无)"))
                .chain(
                    FilterOp::ALL
                        .iter()
                        .enumerate()
                        .map(|(at, op)| SelectOption::new(at, op.label())),
                )
                .collect();
        let first = {
            let form = form.clone();
            Select::new("filter-first-op", ops)
                .size(SelectSize::Compact)
                .selected(Some(self.first_op))
                .accessibility_label("第一个条件")
                .on_change(move |op: &usize, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.first_op = *op;
                        cx.notify();
                    });
                })
        };
        let second = {
            let form = form.clone();
            Select::new("filter-second-op", with_none)
                .size(SelectSize::Compact)
                .selected(Some(self.second_op.unwrap_or(usize::MAX)))
                .accessibility_label("第二个条件")
                .on_change(move |op: &usize, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.second_op = (*op != usize::MAX).then_some(*op);
                        cx.notify();
                    });
                })
        };
        let join = Segmented::new("filter-join")
            .small()
            .child("与")
            .child("或")
            .selected_index(usize::from(!self.and))
            .disabled(self.second_op.is_none())
            .on_click(move |index, _, cx| {
                let _ = form.update(cx, |form, cx| {
                    form.and = *index == 0;
                    cx.notify();
                });
            });
        let line = |pick: Select<usize>, value: &Entity<InputState>, said: &'static str| {
            h_flex().gap_2().child(div().w(px(130.)).child(pick)).child(
                div()
                    .flex_1()
                    .child(Input::new(value).accessibility_label(said)),
            )
        };
        v_flex()
            .gap_2()
            .child(div().text_sm().child("显示行："))
            .child(line(first, &self.first_value, "第一个条件的值"))
            .child(join)
            .child(line(second, &self.second_value, "第二个条件的值"))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("可用 ? 代表单个字符，用 * 代表任意多个字符"),
            )
            .into_any_element()
    }
}

/// The keys of 排序和筛选: Ctrl+Shift+L, and Alt+↓ on a heading of the
/// 筛选.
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
        KeyBinding::new(key("cmd-shift-f", "ctrl-shift-l"), ToggleFilter, context),
        KeyBinding::new("alt-down", ColumnFilterMenu, context),
    ]);
}

impl WorkbookWindow {
    fn ask_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let (sheet, range, _) = self.sort_target(cx);
        let weak = cx.weak_entity();
        crate::entry::open(
            "创建表格",
            [("名称（选区首行作为列名）", String::new())],
            window,
            cx,
            move |v, w, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.edit_sheets("无法创建表格", w, cx, |tx| {
                        tx.create_table(sheet, range, v[0].trim()).map(|_| None)
                    })
                });
                Ok(())
            },
        );
    }
    fn ask_cleanup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use kernova_sheet::cleanup::Cleanup;
        self.before_dialog(window, cx);
        let sheet = self.sheet_grid(cx).sheet;
        let range = to_cell_range(self.grid.read(cx).selection().last());
        let weak = cx.weak_entity();
        crate::entry::open(
            "清洗所选数据",
            [
                ("操作（去空格、转数字、去重或分列）", "去空格".into()),
                ("分列符（单个字符，去重保留首行标题）", ",".into()),
            ],
            window,
            cx,
            move |v, w, cx| {
                let op = match v[0].trim() {
                    "去空格" => Cleanup::Trim,
                    "转数字" => Cleanup::Numbers,
                    "去重" => Cleanup::Distinct,
                    "分列" if v[1].chars().count() == 1 => {
                        Cleanup::Split(v[1].chars().next().unwrap())
                    }
                    "分列" => return Err("请输入一个分列字符。".into()),
                    _ => return Err("请选择列出的操作。".into()),
                };
                let _ = weak.update(cx, |this, cx| {
                    this.edit_sheets("无法清洗数据", w, cx, |tx| {
                        tx.cleanup(sheet, range, op).map(|_| None)
                    })
                });
                Ok(())
            },
        );
    }

    fn ask_pivot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use kernova_sheet::analysis::{Aggregate, Pivot};
        self.before_dialog(window, cx);
        let current = self.sheet_grid(cx).current_sheet();
        let current_id = current.id();
        let existing = current.props().pivot;
        let (source, area) = if let Some(p) = existing {
            (p.source, p.area)
        } else {
            let (s, a, _) = self.sort_target(cx);
            (s, a)
        };
        if area.rows() < 2 || area.cols() < 2 {
            self.notify(
                Toast::warning("请选择包含标题的至少两行两列数据。"),
                window,
                cx,
            );
            return;
        }
        let weak = cx.weak_entity();
        let default_col = if let Some(p) = existing {
            p.column.map(column_name).unwrap_or_default()
        } else if area.cols() > 2 {
            column_name(area.start.col + 1)
        } else {
            String::new()
        };
        crate::entry::open(
            if existing.is_some() {
                "编辑数据透视表"
            } else {
                "数据透视表"
            },
            [
                (
                    "行字段（列字母）",
                    column_name(existing.map_or(area.start.col, |p| p.row)),
                ),
                ("列字段（可留空）", default_col),
                (
                    "值字段",
                    column_name(existing.map_or(area.end.col, |p| p.value)),
                ),
                (
                    "汇总方式（求和、计数、平均值、最大值、最小值）",
                    existing.map_or("求和", |p| p.aggregate.name()).into(),
                ),
            ],
            window,
            cx,
            move |v, w, cx| {
                let index = |s: &str| {
                    kernova_sheet::parse_column(s.trim())
                        .filter(|c| (area.start.col..=area.end.col).contains(c))
                        .ok_or_else(|| {
                            format!(
                                "请输入 {} 到 {} 的列字母。",
                                column_name(area.start.col),
                                column_name(area.end.col)
                            )
                        })
                };
                let row = index(&v[0])?;
                let column = (!v[1].trim().is_empty())
                    .then(|| index(&v[1]))
                    .transpose()?;
                let value = index(&v[2])?;
                let aggregate = match v[3].trim().to_uppercase().as_str() {
                    "求和" | "SUM" => Aggregate::Sum,
                    "计数" | "COUNT" | "COUNTA" => Aggregate::Count,
                    "平均值" | "AVERAGE" => Aggregate::Average,
                    "最大值" | "MAX" => Aggregate::Max,
                    "最小值" | "MIN" => Aggregate::Min,
                    _ => return Err("请选择列出的汇总方式。".into()),
                };
                let pivot = Pivot {
                    source,
                    area,
                    row,
                    column,
                    value,
                    aggregate,
                };
                let _ = weak.update(cx, |this, cx| {
                    this.edit_sheets("无法生成数据透视表", w, cx, |tx| {
                        if existing.is_some() {
                            tx.update_pivot(current_id, pivot).map(|_| Some(current_id))
                        } else {
                            tx.pivot(pivot).map(Some)
                        }
                    })
                });
                Ok(())
            },
        );
    }

    fn ask_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use kernova_sheet::analysis::{Comparison, Highlight, Visual, VisualRule};
        self.before_dialog(window, cx);
        let sheet = self.sheet_grid(cx).sheet;
        let range = to_cell_range(self.grid.read(cx).selection().last());
        let weak = cx.weak_entity();
        crate::entry::open(
            "条件格式",
            [
                ("比较符、数据条、色阶、图标集或清除", ">".into()),
                ("比较值或色阶起始色（默认白色）", "0".into()),
                ("填充色（六位十六进制）", "#BEE9D7".into()),
            ],
            window,
            cx,
            move |v, w, cx| {
                let op = v[0].trim();
                let color = |input: &str| {
                    let s = input.trim().trim_start_matches('#');
                    u32::from_str_radix(s, 16)
                        .ok()
                        .filter(|_| s.len() == 6)
                        .ok_or("请填写六位色值。")
                };
                let visual = match op {
                    "数据条" => Some(Visual::Bar(color(&v[2])?)),
                    "色阶" => Some(Visual::Scale {
                        low: if v[1].trim() == "0" || v[1].is_empty() {
                            0xffffff
                        } else {
                            color(&v[1])?
                        },
                        high: color(&v[2])?,
                    }),
                    "图标集" | "箭头" => Some(Visual::Arrows),
                    _ => None,
                };
                let rule = if op == "清除" || visual.is_some() {
                    None
                } else {
                    let comparison = match op {
                        ">" => Comparison::Greater,
                        "<" => Comparison::Less,
                        "=" => Comparison::Equal,
                        ">=" | "≥" => Comparison::AtLeast,
                        "<=" | "≤" => Comparison::AtMost,
                        _ => {
                            return Err(
                                "请填写 >、<、=、>=、<=、数据条、色阶、图标集或清除。".into()
                            );
                        }
                    };
                    let threshold = v[1]
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or("请输入有效数字。")?;
                    let hex = v[2].trim().trim_start_matches('#');
                    let rgb = u32::from_str_radix(hex, 16)
                        .ok()
                        .filter(|_| hex.len() == 6)
                        .ok_or("请填写六位色值。")?;
                    Some(Highlight {
                        range,
                        comparison,
                        threshold,
                        rgb,
                    })
                };
                let _ = weak.update(cx, |this, cx| {
                    let mut rules = this
                        .sheet_grid(cx)
                        .current_sheet()
                        .props()
                        .highlights
                        .clone();
                    let mut visuals = this.sheet_grid(cx).current_sheet().props().visuals.clone();
                    if let Some(visual) = visual {
                        visuals.retain(|r| {
                            r.range != range
                                || std::mem::discriminant(&r.visual)
                                    != std::mem::discriminant(&visual)
                        });
                        visuals.push(VisualRule { range, visual });
                    } else if let Some(rule) = rule {
                        rules.insert(0, rule)
                    } else {
                        visuals.retain(|r| !r.range.intersects(&range));
                        rules.retain(|r| !r.range.intersects(&range))
                    }
                    this.edit_sheets("无法修改条件格式", w, cx, |tx| {
                        tx.visuals(sheet, visuals)?;
                        tx.highlights(sheet, rules).map(|_| None)
                    });
                });
                Ok(())
            },
        )
    }
}

#[cfg(test)]
mod rules {
    use super::*;
    use kernova_sheet::Origin;

    #[::core::prelude::v1::test]
    fn headings_are_text_over_numbers_or_set_apart() {
        let mut wb = Workbook::new();
        let sheet = wb.sheets()[0].id();
        wb.edit(Origin::User, |tx| {
            for (place, text) in [
                ("A1", "产品"),
                ("B1", "一月"),
                ("A2", "苹果"),
                ("B2", "1200"),
            ] {
                tx.set_input(sheet, place.parse().unwrap(), text)?;
            }
            for (place, text) in [("D1", "甲"), ("D2", "乙"), ("D3", "丙")] {
                tx.set_input(sheet, place.parse().unwrap(), text)?;
            }
            Ok(())
        })
        .unwrap();
        assert!(guess_headings(&wb, sheet, "A1:B2".parse().unwrap()));
        assert!(!guess_headings(&wb, sheet, "D1:D3".parse().unwrap()));
        wb.edit(Origin::User, |tx| {
            tx.set_style(
                sheet,
                "D1".parse().unwrap(),
                kernova_sheet::CellStyle {
                    bold: true,
                    ..Default::default()
                },
            )
        })
        .unwrap();
        assert!(guess_headings(&wb, sheet, "D1:D3".parse().unwrap()));
        assert!(!guess_headings(&wb, sheet, "B2:B2".parse().unwrap()));
    }
}
