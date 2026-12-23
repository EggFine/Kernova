//! 计算, as Excel has it: 计算选项 (自动, 手动 and 迭代计算), 开始计算 (F9),
//! 计算工作表 (Shift+F9), and what the status bar says of formulas that wait
//! or go round in a circle.

use super::WorkbookWindow;
use super::grid::{SheetGrid, to_cell};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::{Calculation, CellRef, SheetId};
use neo_ui::grid::GridSelection;
use neo_ui::ribbon::{RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, DropdownMenu as _, Input, MenuItem, Toast, field,
    fields,
};

actions!(
    kernova_workbook,
    [CalculateNow, CalculateSheet, CalculateEverything]
);

impl WorkbookWindow {
    /// The group 计算 of 公式.
    pub(super) fn calculation_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let options = self.sheet_grid(cx).workbook.calculation();
        let book = cx.entity().downgrade();
        let choose = Button::new("calculation-options")
            .ghost()
            .compact()
            .icon(IconName::Settings)
            .label("计算选项")
            .tooltip("计算选项：改了单元格以后自动计算，还是等按 F9 再算")
            .dropdown_menu(move |menu, _, _| {
                let mode = |label: &'static str, manual: bool| {
                    let book = book.clone();
                    MenuItem::new(label)
                        .checked(options.manual == manual)
                        .on_click(move |_, window, cx| {
                            let options = Calculation { manual, ..options };
                            let _ = book.update(cx, |this, cx| {
                                this.set_calculation(options, window, cx);
                            });
                        })
                };
                let ask = book.clone();
                menu.item(mode("自动", false))
                    .item(mode("手动", true))
                    .separator()
                    .item(
                        MenuItem::new("迭代计算…")
                            .checked(options.iterate)
                            .on_click(move |_, window, cx| {
                                let _ = ask.update(cx, |this, cx| this.ask_iteration(window, cx));
                            }),
                    )
            });
        let small = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .tooltip(tip)
        };
        RibbonGroup::new("calculation", "计算")
            .icon(IconName::Calculator)
            .fold_order(4)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(choose))
                    .child(
                        ribbon_row().child(
                            small(
                                "calculate-now",
                                IconName::Calculator,
                                "开始计算",
                                "开始计算 (F9)：计算整个工作簿里还没算的公式",
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.calculate(None, window, cx);
                                },
                            )),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            small(
                                "calculate-sheet",
                                IconName::Sheet,
                                "计算工作表",
                                "计算工作表 (Shift+F9)：只计算这张工作表",
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    let sheet = this.sheet_grid(cx).sheet;
                                    this.calculate(Some(sheet), window, cx);
                                },
                            )),
                        ),
                    ),
            )
    }

    pub(super) fn set_calculation(
        &mut self,
        options: Calculation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        self.recalculate_with(cx, |book| book.set_calculation(options));
        self.focus_grid(window, cx);
    }

    /// Calculates what waits, or one sheet.
    fn calculate(&mut self, sheet: Option<SheetId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        self.recalculate_with(cx, |book| match sheet {
            Some(sheet) => book.workbook.calculate_sheet(sheet),
            None => book.workbook.calculate(),
        });
        self.focus_grid(window, cx);
    }

    /// By hand, saving calculates what waits, unless that is off (保存前重新
    /// 计算工作簿).
    pub(super) fn calculate_before_saving(&mut self, cx: &mut Context<Self>) {
        let workbook = &self.sheet_grid(cx).workbook;
        if workbook.is_stale() && workbook.calculation().before_saving {
            self.recalculate_with(cx, |book| book.workbook.recalculate());
        }
    }

    fn recalculate_with(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut SheetGrid)) {
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            f(book);
            book.changed = true;
            book.values_changed();
            cx.notify();
        });
    }

    /// 迭代计算: whether formulas that go round in a circle are worked out
    /// again and again, how often, and until when.
    fn ask_iteration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let options = self.sheet_grid(cx).workbook.calculation();
        let book = cx.entity().downgrade();
        let form = cx.new(|cx| IterationForm {
            iterate: options.iterate,
            times: cx.new(|cx| {
                InputState::new(window, cx).default_value(options.iterations.to_string())
            }),
            change: cx.new(|cx| {
                InputState::new(window, cx).default_value(options.least_change.to_string())
            }),
            error: None,
        });
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let (form, book) = (form.clone(), book.clone());
                move |window: &mut Window, cx: &mut App| {
                    let Some(options) = form.update(cx, |form, cx| form.validated(options, cx))
                    else {
                        return false;
                    };
                    let _ = book.update(cx, |this, cx| this.set_calculation(options, window, cx));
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
                .title("迭代计算")
                .w(px(420.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-iteration").child(
                        Button::new("apply-iteration")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// What the status bar says of formulas that wait for F9 or go round in
    /// a circle.
    pub(super) fn calculation_status(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let workbook = &self.sheet_grid(cx).workbook;
        let mut said = Vec::new();
        if workbook.is_stale() {
            said.push(
                status_button("status-stale", "计算", "有公式还没有算，点这里或按 F9 计算")
                    .on_click(cx.listener(|this, _, window, cx| this.calculate(None, window, cx)))
                    .into_any_element(),
            );
        }
        let circle = workbook
            .circle()
            .filter(|_| !workbook.calculation().iterate);
        if let Some((sheet, at)) = circle {
            let place = self.place_name(sheet, at, cx);
            said.push(
                status_button(
                    "status-circle",
                    format!("循环引用：{place}"),
                    "这个公式直接或间接用到了自己，点这里过去看",
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_cell(sheet, at, window, cx);
                }))
                .into_any_element(),
            );
        }
        said
    }

    /// A cell as said in passing: with its sheet when that is not shown.
    fn place_name(&self, sheet: SheetId, at: CellRef, cx: &App) -> String {
        let book = self.sheet_grid(cx);
        match book.workbook.sheet(sheet) {
            Some(there) if sheet != book.sheet => format!("{}!{at}", there.name()),
            _ => at.to_string(),
        }
    }

    pub(super) fn go_to_cell(
        &mut self,
        sheet: SheetId,
        at: CellRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.select_sheet(sheet, window, cx) {
            return;
        }
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(GridSelection::cell(to_cell(at)), cx);
            grid.scroll_to(to_cell(at), cx);
        });
        self.focus_grid(window, cx);
    }

    /// Says it once when a formula comes to go round in a circle, as Excel
    /// does.
    pub(super) fn warn_of_circles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workbook = &self.sheet_grid(cx).workbook;
        let circle = workbook
            .circle()
            .filter(|_| !workbook.calculation().iterate);
        let before = std::mem::replace(&mut self.circle, circle);
        if let (None, Some((sheet, at))) = (before, circle) {
            let place = self.place_name(sheet, at, cx);
            self.notify(
                Toast::warning(format!(
                    "{place} 的公式直接或间接用到了自己，算不出结果。改一下公式，或者在“公式”的“计算选项”里打开迭代计算。"
                ))
                .title("循环引用"),
                window,
                cx,
            );
        }
    }

    /// Keeps the outline round the array that the active cell is part of.
    pub(super) fn outline_spill(&mut self, cx: &mut Context<Self>) {
        // The colour the grid outlines the selection in, on white paper.
        let colour = neo_look::light_primary(cx);
        self.grid.update(cx, |grid, cx| {
            let active = super::grid::to_ref(grid.selection().active());
            let book = grid.delegate_mut();
            let spill = book.workbook.spill_at(book.sheet, active);
            if book.spill != spill || (spill.is_some() && book.spill_colour != colour) {
                book.spill = spill;
                book.spill_colour = colour;
                grid.refresh(cx);
            }
        });
    }

    pub(super) fn calculation_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &CalculateNow, window, cx| {
            if !this.work_out(window, cx) {
                this.calculate(None, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &CalculateSheet, window, cx| {
            let sheet = this.sheet_grid(cx).sheet;
            this.calculate(Some(sheet), window, cx);
        }))
        .on_action(cx.listener(|this, _: &CalculateEverything, window, cx| {
            this.commit_typing(window, cx);
            this.recalculate_with(cx, |book| book.workbook.recalculate());
        }))
    }
}

fn status_button(id: &'static str, label: impl Into<SharedString>, tip: &'static str) -> Button {
    Button::new(id).ghost().compact().label(label).tooltip(tip)
}

struct IterationForm {
    iterate: bool,
    times: Entity<InputState>,
    change: Entity<InputState>,
    error: Option<SharedString>,
}

impl IterationForm {
    /// `options` with what the form has, or `None` and an error shown.
    fn validated(&mut self, options: Calculation, cx: &mut Context<Self>) -> Option<Calculation> {
        let most = Calculation::MOST_ITERATIONS;
        let times = self.times.read(cx).value().trim().parse::<u32>().ok();
        let change = self.change.read(cx).value().trim().parse::<f64>().ok();
        let times = times.filter(|times| (1..=most).contains(times));
        let change = change.filter(|change| change.is_finite() && *change >= 0.0);
        self.error = match (times, change) {
            (None, _) => Some(format!("最多迭代次数请输入 1 到 {most} 之间的整数。").into()),
            (_, None) => Some("最大误差请输入 0 或更大的数。".into()),
            _ => None,
        };
        cx.notify();
        Some(Calculation {
            iterate: self.iterate,
            iterations: times?,
            least_change: change?,
            ..options
        })
    }
}

impl Render for IterationForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            // As much room under the title as under a field.
            .pt_3()
            .child(
                field()
                    .child(
                        Checkbox::new("iterate")
                            .label("启用迭代计算")
                            .checked(self.iterate)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.iterate = *on;
                                cx.notify();
                            })),
                    )
                    .description("公式直接或间接用到自己时，从上次的结果开始一遍一遍地算。"),
            )
            .child(
                field()
                    .label("最多迭代次数")
                    .child(Input::new(&self.times).accessibility_label("最多迭代次数")),
            )
            .child(
                field()
                    .label("最大误差")
                    .child(Input::new(&self.change).accessibility_label("最大误差"))
                    .description("一遍算下来，结果的变化比它小就停。"),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

/// F9, Shift+F9 and Ctrl+Alt+F9.
pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("f9", CalculateNow, context),
        KeyBinding::new("shift-f9", CalculateSheet, context),
        KeyBinding::new("ctrl-alt-f9", CalculateEverything, context),
        KeyBinding::new("ctrl-alt-shift-f9", CalculateEverything, context),
    ]);
}
