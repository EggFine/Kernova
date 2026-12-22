//! 粘贴's options and 选择性粘贴 (Ctrl+Alt+V), and 填充: down, right,
//! up and left (Ctrl+D, Ctrl+R), and the 序列 dialog, as Excel has them.

use super::WorkbookWindow;
use super::grid::{to_cell_range, to_range};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::{
    CellRange, CellRef, DateUnit, EditError, PasteOptions, PasteWhat, Series, SeriesType,
};
use neo_ui::grid::GridSelection;
use neo_ui::{Button, Checkbox, Dialog, DialogFooter, Input, Segmented, Toast, field, fields};

actions!(kernova_workbook_paste, [PasteSpecial, FillDown, FillRight]);

/// Which way 填充 copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fill {
    Down,
    Right,
    Up,
    Left,
}

impl Fill {
    /// The line a fill copies from and the cells it fills, for one range
    /// selected: its first row or column, or, when it is one line, the line
    /// before it, as Excel's Ctrl+D takes the row above.
    fn plan(self, range: CellRange) -> Option<(CellRange, CellRange)> {
        let (start, end) = (range.start, range.end);
        let row = |r: u32| CellRange::new(CellRef::new(r, start.col), CellRef::new(r, end.col));
        let col = |c: u32| CellRange::new(CellRef::new(start.row, c), CellRef::new(end.row, c));
        Some(match self {
            Fill::Down if range.rows() == 1 => {
                let above = start.row.checked_sub(1)?;
                (
                    row(above),
                    CellRange::new(CellRef::new(above, start.col), end),
                )
            }
            Fill::Down => (row(start.row), range),
            Fill::Up if range.rows() == 1 => {
                let below = end.row + 1;
                CellRef::new(below, end.col).is_valid().then_some(())?;
                (
                    row(below),
                    CellRange::new(start, CellRef::new(below, end.col)),
                )
            }
            Fill::Up => (row(end.row), range),
            Fill::Right if range.cols() == 1 => {
                let left = start.col.checked_sub(1)?;
                (
                    col(left),
                    CellRange::new(CellRef::new(start.row, left), end),
                )
            }
            Fill::Right => (col(start.col), range),
            Fill::Left if range.cols() == 1 => {
                let right = end.col + 1;
                CellRef::new(end.row, right).is_valid().then_some(())?;
                (
                    col(right),
                    CellRange::new(start, CellRef::new(end.row, right)),
                )
            }
            Fill::Left => (col(end.col), range),
        })
    }
}

impl WorkbookWindow {
    /// Pastes what was copied as `options` asks: 粘贴's menu and the
    /// 选择性粘贴 dialog.
    pub(super) fn paste_as(
        &mut self,
        options: PasteOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let target = self.grid.read(cx).selection().last();
        let result = self.grid.update(cx, |grid, cx| {
            let result = grid.delegate_mut().paste_text(&text, target, options);
            if grid.delegate().copied.as_ref().is_some_and(|c| c.spent) {
                grid.set_copy_marquee(None, cx);
            }
            cx.notify();
            result
        });
        match result {
            Ok(Some(range)) => self.select_pasted(range, cx),
            Ok(None) => {}
            Err(error) => self.notify(
                Toast::error(error.to_string()).title("无法粘贴"),
                window,
                cx,
            ),
        }
        self.focus_grid(window, cx);
    }

    /// Selects the cells a paste put down, as Excel does.
    pub(super) fn select_pasted(&mut self, range: CellRange, cx: &mut Context<Self>) {
        let range = to_range(range);
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(GridSelection::range(range.start, range.end), cx);
        });
    }

    fn paste_special(&mut self, _: &PasteSpecial, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_paste_special(window, cx);
    }

    /// 选择性粘贴: what to paste, and whether to skip empty cells and swap
    /// rows and columns.
    pub(super) fn ask_paste_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let form = cx.new(|_| PasteForm {
            options: PasteOptions::default(),
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let options = form.read(cx).options;
                    let _ = book.update(cx, |this, cx| this.paste_as(options, window, cx));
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
                .title("选择性粘贴")
                .w(px(420.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-paste-special").child(
                        Button::new("apply-paste-special")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    fn fill_down(&mut self, _: &FillDown, window: &mut Window, cx: &mut Context<Self>) {
        self.fill(Fill::Down, window, cx);
    }

    fn fill_right(&mut self, _: &FillRight, window: &mut Window, cx: &mut Context<Self>) {
        self.fill(Fill::Right, window, cx);
    }

    /// 填充 and Ctrl+D, Ctrl+R: each range selected copies its first row or
    /// column over the rest, formulas moving with each copy.
    pub(super) fn fill(&mut self, fill: Fill, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let plans: Vec<(CellRange, CellRange)> = self
            .grid
            .read(cx)
            .selection()
            .ranges()
            .iter()
            .filter_map(|range| fill.plan(to_cell_range(*range)))
            .collect();
        if plans.is_empty() {
            return;
        }
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let filled: Vec<CellRange> = plans.iter().map(|(_, to)| *to).collect();
            let whole = book.keeps_arrays(sheet, &filled);
            let result = whole.and_then(|()| {
                book.edit(|tx| {
                    for (from, to) in &plans {
                        if to.len() > super::grid::MOST_CELLS {
                            return Err(EditError::Invalid("要填充的区域太大。"));
                        }
                        tx.fill(sheet, *from, *to)?;
                    }
                    Ok(())
                })
            });
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(
                Toast::error(error.to_string()).title("无法填充"),
                window,
                cx,
            );
        }
        self.focus_grid(window, cx);
    }

    /// The fill handle let go of: `to` filled from `from` as Excel's handle
    /// fills it, a series carried on or the cells repeated; dragged back
    /// inside, the cells it no longer covers are emptied, as in Excel.
    pub(super) fn fill_by_handle(
        &mut self,
        from: neo_ui::grid::GridRange,
        to: neo_ui::grid::GridRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (from, to) = (to_cell_range(from), to_cell_range(to));
        let shrunk = from.contains(to.start) && from.contains(to.end);
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let result = book.edit_range(|tx| {
                if to.len() > super::grid::MOST_CELLS {
                    return Err(EditError::Invalid("要填充的区域太大。"));
                }
                if shrunk {
                    // What the handle let go of.
                    let cut = beyond(to, from);
                    tx.clear_contents(sheet, cut)?;
                    Ok(cut)
                } else {
                    tx.auto_fill(sheet, from, to)?;
                    Ok(beyond(from, to))
                }
            });
            cx.notify();
            result
        });
        if let Err(error) = result {
            // Back to what was selected, with nothing filled.
            self.grid.update(cx, |grid, cx| {
                grid.set_selection(
                    GridSelection::range(to_range(from).start, to_range(from).end),
                    cx,
                )
            });
            self.notify(
                Toast::error(error.to_string()).title("无法填充"),
                window,
                cx,
            );
        }
        self.focus_grid(window, cx);
    }

    /// 序列: fills the selection from the first cell of each row or column,
    /// as Excel's dialog does.
    pub(super) fn ask_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let range = to_cell_range(self.grid.read(cx).selection().last());
        let form = cx.new(|cx| SeriesForm {
            // A selection wider than it is tall is filled along its rows.
            rows: range.cols() > range.rows(),
            kind: SeriesType::Linear,
            unit: DateUnit::Day,
            step: cx.new(|cx| InputState::new(window, cx).default_value("1")),
            stop: cx.new(|cx| InputState::new(window, cx)),
            error: None,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some(series) = form.update(cx, |form, cx| form.validated(cx)) else {
                        return false;
                    };
                    let _ = book.update(cx, |this, cx| this.fill_series(range, series, window, cx));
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
                .title("序列")
                .w(px(440.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-series").child(
                        Button::new("apply-series")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    pub(super) fn fill_series(
        &mut self,
        range: CellRange,
        series: Series,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let whole = book.keeps_arrays(sheet, &[range]);
            let result = whole.and_then(|()| book.edit(|tx| tx.fill_series(sheet, range, series)));
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(
                Toast::error(error.to_string()).title("无法填充序列"),
                window,
                cx,
            );
        }
        self.focus_grid(window, cx);
    }

    pub(super) fn paste_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::paste_special))
            .on_action(cx.listener(Self::fill_down))
            .on_action(cx.listener(Self::fill_right))
    }
}

/// 选择性粘贴's choices.
struct PasteForm {
    options: PasteOptions,
}

/// What the dialog offers to paste, in Excel's order.
const PASTE_WHAT: [(PasteWhat, &str); 5] = [
    (PasteWhat::All, "全部"),
    (PasteWhat::Formulas, "公式"),
    (PasteWhat::Values, "数值"),
    (PasteWhat::Formats, "格式"),
    (PasteWhat::ColumnWidths, "列宽"),
];

impl Render for PasteForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = PASTE_WHAT
            .iter()
            .position(|(what, _)| *what == self.options.what)
            .unwrap_or(0);
        let form = cx.entity().downgrade();
        let choose = PASTE_WHAT.iter().fold(
            Segmented::new("paste-what").selected_index(chosen),
            |choices, (_, label)| choices.child(*label),
        );
        let toggle =
            |id: &'static str, label: &'static str, on: bool, set: fn(&mut PasteOptions, bool)| {
                let form = form.clone();
                Checkbox::new(id)
                    .label(label)
                    .checked(on)
                    .on_click(move |checked, _, cx| {
                        let _ = form.update(cx, |form, cx| {
                            set(&mut form.options, *checked);
                            cx.notify();
                        });
                    })
            };
        fields()
            .child(field().label("粘贴").child(choose.on_click({
                let form = form.clone();
                move |at, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.options.what = PASTE_WHAT[*at].0;
                        cx.notify();
                    });
                }
            })))
            .child(
                field().child(
                    h_flex()
                        .gap_4()
                        .child(toggle(
                            "skip-blanks",
                            "跳过空单元",
                            self.options.skip_blanks,
                            |options, on| options.skip_blanks = on,
                        ))
                        .child(toggle(
                            "transpose",
                            "转置",
                            self.options.transpose,
                            |options, on| options.transpose = on,
                        )),
                ),
            )
    }
}

/// The 序列 dialog's choices.
struct SeriesForm {
    rows: bool,
    kind: SeriesType,
    unit: DateUnit,
    step: Entity<InputState>,
    stop: Entity<InputState>,
    error: Option<SharedString>,
}

const KINDS: [&str; 4] = ["等差序列", "等比序列", "日期", "自动填充"];
const UNITS: [(DateUnit, &str); 4] = [
    (DateUnit::Day, "日"),
    (DateUnit::Weekday, "工作日"),
    (DateUnit::Month, "月"),
    (DateUnit::Year, "年"),
];

impl SeriesForm {
    fn kind_index(&self) -> usize {
        match self.kind {
            SeriesType::Linear => 0,
            SeriesType::Growth => 1,
            SeriesType::Date(_) => 2,
            SeriesType::AutoFill => 3,
        }
    }

    fn validated(&mut self, cx: &mut Context<Self>) -> Option<Series> {
        let number = |input: &Entity<InputState>, cx: &App| {
            let text = input.read(cx).value().trim().to_owned();
            (!text.is_empty()).then(|| text.parse::<f64>().ok().filter(|x| x.is_finite()))
        };
        let step = number(&self.step, cx);
        let stop = number(&self.stop, cx);
        let (step, stop) = match (step, stop) {
            (Some(Some(step)), Some(Some(stop))) => (step, Some(stop)),
            (Some(Some(step)), None) => (step, None),
            (None, _) if self.kind == SeriesType::AutoFill => (1.0, None),
            _ => {
                self.error = Some("步长值和终止值要是数。".into());
                cx.notify();
                return None;
            }
        };
        self.error = None;
        cx.notify();
        Some(Series {
            rows: self.rows,
            kind: self.kind,
            step,
            stop,
        })
    }
}

impl Render for SeriesForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let set = move |change: fn(&mut SeriesForm, usize)| {
            let form = form.clone();
            move |at: &usize, _: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    change(form, *at);
                    cx.notify();
                });
            }
        };
        let dates = matches!(self.kind, SeriesType::Date(_));
        let unit = UNITS
            .iter()
            .position(|(unit, _)| *unit == self.unit)
            .unwrap_or(0);
        fields()
            .child(
                field().label("序列产生在").child(
                    Segmented::new("series-along")
                        .child("行")
                        .child("列")
                        .selected_index(if self.rows { 0 } else { 1 })
                        .on_click(set(|form, at| form.rows = at == 0)),
                ),
            )
            .child(
                field().label("类型").child(
                    KINDS
                        .iter()
                        .fold(Segmented::new("series-kind"), |choices, label| {
                            choices.child(*label)
                        })
                        .selected_index(self.kind_index())
                        .on_click(set(|form, at| {
                            form.kind = match at {
                                0 => SeriesType::Linear,
                                1 => SeriesType::Growth,
                                2 => SeriesType::Date(form.unit),
                                _ => SeriesType::AutoFill,
                            }
                        })),
                ),
            )
            .child(
                field().label("日期单位").child(
                    UNITS
                        .iter()
                        .fold(Segmented::new("series-unit"), |choices, (_, label)| {
                            choices.child(*label)
                        })
                        .selected_index(unit)
                        .disabled(!dates)
                        .on_click(set(|form, at| {
                            form.unit = UNITS[at].0;
                            if matches!(form.kind, SeriesType::Date(_)) {
                                form.kind = SeriesType::Date(form.unit);
                            }
                        })),
                ),
            )
            .child(field().label("步长值").child(Input::new(&self.step)))
            .child(field().label("终止值").child(Input::new(&self.stop)))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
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
        KeyBinding::new(key("cmd-ctrl-v", "ctrl-alt-v"), PasteSpecial, context),
        KeyBinding::new(key("cmd-d", "ctrl-d"), FillDown, context),
        KeyBinding::new(key("cmd-r", "ctrl-r"), FillRight, context),
    ]);
}

/// The rows or columns that a range has beyond another inside it, on one of
/// its sides.
fn beyond(inner: CellRange, outer: CellRange) -> CellRange {
    let mut rest = outer;
    if outer.end.row > inner.end.row {
        rest.start.row = inner.end.row + 1;
    } else if outer.start.row < inner.start.row {
        rest.end.row = inner.start.row - 1;
    } else if outer.end.col > inner.end.col {
        rest.start.col = inner.end.col + 1;
    } else if outer.start.col < inner.start.col {
        rest.end.col = inner.start.col - 1;
    }
    rest
}

#[cfg(test)]
mod rules {
    use super::*;

    fn range(text: &str) -> CellRange {
        text.parse().unwrap()
    }

    #[::core::prelude::v1::test]
    fn fills_copy_from_the_first_line_or_the_one_before() {
        assert_eq!(
            Fill::Down.plan(range("B2:C5")),
            Some((range("B2:C2"), range("B2:C5")))
        );
        // One row takes the row above, as Excel's Ctrl+D does.
        assert_eq!(
            Fill::Down.plan(range("B4:C4")),
            Some((range("B3:C3"), range("B3:C4")))
        );
        assert_eq!(Fill::Down.plan(range("A1:C1")), None);
        assert_eq!(
            Fill::Right.plan(range("C2")),
            Some((range("B2"), range("B2:C2")))
        );
        assert_eq!(
            Fill::Up.plan(range("B2:B5")),
            Some((range("B5"), range("B2:B5")))
        );
        assert_eq!(
            Fill::Left.plan(range("B2:D2")),
            Some((range("D2"), range("B2:D2")))
        );
    }
}
