//! 公式, as Excel has it: 插入函数 (the dialog, fx and Shift+F3), 自动求和
//! (Alt+=), the function library's menus, 显示公式 (Ctrl+`), and the hint
//! that shows a function's arguments while it is typed.

use super::WorkbookWindow;
use super::grid::{to_cell_range, to_ref};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::formula::{Category, FunctionHelp, call_at_end, function_help, functions_in};
use kernova_sheet::{CellRange, CellRef, Value};
use neo_ui::ribbon::{RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{
    Button, Dialog, DialogFooter, DropdownMenu as _, Input, MenuItem, Segmented, Toast, field,
    fields,
};

actions!(
    kernova_workbook_formulas,
    [InsertFunction, AutoSum, ShowFormulas]
);

/// 自动求和's functions, as its menu lists them.
const SUMS: [(&str, &str); 5] = [
    ("SUM", "求和"),
    ("AVERAGE", "平均值"),
    ("COUNT", "计数"),
    ("MAX", "最大值"),
    ("MIN", "最小值"),
];

/// Where 自动求和 looks from `at`: the numbers right above it, or else
/// those right to its left, as Excel does; `None` where neither has any.
pub(super) fn sum_range(value: impl Fn(CellRef) -> Value, at: CellRef) -> Option<CellRange> {
    let number = |at: CellRef| matches!(value(at), Value::Number(_));
    let run = |step: &dyn Fn(CellRef) -> Option<CellRef>| -> Option<CellRange> {
        let first = step(at).filter(|first| number(*first))?;
        let mut last = first;
        while let Some(next) = step(last).filter(|next| number(*next)) {
            last = next;
        }
        Some(CellRange::new(last, first))
    };
    let up = |at: CellRef| at.row.checked_sub(1).map(|row| CellRef::new(row, at.col));
    let left = |at: CellRef| at.col.checked_sub(1).map(|col| CellRef::new(at.row, col));
    run(&up).or_else(|| run(&left))
}

impl WorkbookWindow {
    /// Starts typing `=NAME(` in the active cell, or adds `NAME(` to what
    /// is being typed.
    pub(super) fn insert_function(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.to_owned();
        self.grid.update(cx, |grid, cx| {
            let edit = grid.edit();
            let typed = edit.read(cx).is_editing().then(|| edit.read(cx).text(cx));
            let text = match typed {
                Some(typed) if typed.starts_with('=') => format!("{typed}{name}("),
                _ => format!("={name}("),
            };
            grid.cancel_edit(window, cx);
            grid.begin_edit(Some(text.into()), window, cx);
        });
        cx.notify();
    }

    /// 自动求和: on one cell, `=SUM(` the numbers above it or to its left,
    /// to be checked and kept with Enter; on a range, the sums of its
    /// columns put below them at once.
    pub(super) fn auto_sum(&mut self, function: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let book = self.sheet_grid(cx);
        let sheet = book.sheet;
        let selection = self.grid.read(cx).selection();
        let active = to_ref(selection.active());
        let range = to_cell_range(selection.last());
        let workbook = &book.workbook;
        let value = |at: CellRef| workbook.value(sheet, at);
        if range.len() == 1 {
            let reference = sum_range(value, active)
                .map(|range| {
                    if range.len() == 1 {
                        range.start.to_string()
                    } else {
                        format!("{}:{}", range.start, range.end)
                    }
                })
                .unwrap_or_default();
            let text = format!("={function}({reference})");
            self.grid.update(cx, |grid, cx| {
                grid.begin_edit(Some(text.into()), window, cx);
            });
            cx.notify();
            return;
        }
        // The last row takes the sums when it is empty, or else the row
        // below the range.
        let last_empty = (range.start.col..=range.end.col)
            .all(|col| matches!(value(CellRef::new(range.end.row, col)), Value::Empty));
        let (to, above) = if last_empty && range.rows() > 1 {
            (range.end.row, range.end.row - 1)
        } else {
            (range.end.row + 1, range.end.row)
        };
        let formulas: Vec<(CellRef, String)> = (range.start.col..=range.end.col)
            .filter(|col| {
                (range.start.row..=above)
                    .any(|row| matches!(value(CellRef::new(row, *col)), Value::Number(_)))
            })
            .map(|col| {
                let (top, bottom) = (CellRef::new(range.start.row, col), CellRef::new(above, col));
                (
                    CellRef::new(to, col),
                    format!("={function}({top}:{bottom})"),
                )
            })
            .collect();
        if formulas.is_empty() {
            self.notify(Toast::info("选定区域里没有数字可以求和。"), window, cx);
            return;
        }
        if formulas
            .iter()
            .any(|(at, _)| !matches!(value(*at), Value::Empty))
        {
            self.notify(
                Toast::info("下面一行已经有内容。请在要求和的数字下面留一行空白再试。"),
                window,
                cx,
            );
            return;
        }
        let result = self.grid.update(cx, |grid, cx| {
            let result = grid.delegate_mut().edit(|tx| {
                for (at, formula) in &formulas {
                    tx.set_input(sheet, *at, formula)?;
                }
                Ok(())
            });
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()), window, cx);
        }
        self.focus_grid(window, cx);
    }

    /// 显示公式: the cells show their formulas, or their values again.
    pub(super) fn toggle_show_formulas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            book.show_formulas = !book.show_formulas;
            grid.refresh(cx);
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// 插入函数: Excel's dialog, to look for a function by what it does or
    /// by category, and start typing it.
    pub(super) fn ask_insert_function(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("请输入一条简短说明来描述您想做什么")
        });
        let form = cx.new(|cx| {
            let typed = cx.subscribe(&search, |_: &mut InsertFunctionForm, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            InsertFunctionForm {
                search: search.clone(),
                category: None,
                chosen: function_help("SUM"),
                _typed: typed,
            }
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some(chosen) = form.read(cx).chosen else {
                        return false;
                    };
                    window.close_dialog(cx);
                    let _ =
                        book.update(cx, |this, cx| this.insert_function(chosen.name, window, cx));
                    true
                }
            };
            let ok = {
                let apply = apply.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    apply(window, cx);
                }
            };
            dialog
                .title("插入函数")
                .w(px(560.))
                .child(form.clone())
                .on_ok(move |_, window, cx| {
                    apply(window, cx);
                    false
                })
                .footer(
                    DialogFooter::new().cancel("cancel-function").child(
                        Button::new("apply-function")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// While a function's arguments are typed, its syntax with the one
    /// being typed in bold, and what it does, under the cell as Excel's
    /// hint shows them, or under the formula bar when it is typed there.
    pub(super) fn function_hint(&self, window: &mut Window, cx: &App) -> Option<AnyElement> {
        let grid = self.grid.read(cx);
        let edit = grid.edit();
        let edit = edit.read(cx);
        if !edit.is_editing() {
            return None;
        }
        let text = edit.text(cx);
        if !text.starts_with('=') {
            return None;
        }
        let (name, arg) = call_at_end(&text)?;
        let help = function_help(&name)?;
        let current = help.arg_at(arg);
        let mut parts = vec![div().child(format!("{}(", help.name)).into_any_element()];
        for (at, said) in help.args.iter().enumerate() {
            if at > 0 {
                parts.push(div().child(", ").into_any_element());
            }
            parts.push(
                div()
                    .when(current == Some(at), |part| {
                        part.font_weight(FontWeight::BOLD).underline()
                    })
                    .child(*said)
                    .into_any_element(),
            );
        }
        parts.push(div().child(")").into_any_element());
        let sheet = self.sheet_bounds.get();
        let cell = grid.cell_bounds(edit.target());
        // The field over the cell grows right as the text does, and then
        // down: the hint goes under the lines it takes, about.
        let zoom = grid.zoom();
        let style = self.active_style(cx);
        let lines = |cell: Bounds<Pixels>, window: &mut Window| -> f32 {
            let at_100 = f32::from(cell.size.width) / zoom;
            let widest = super::grid::text_width(window, &text, &style);
            let room = (f32::from(sheet.right() - cell.left()) / zoom).max(at_100);
            let width = (widest + 10.).max(at_100).min(room) - 14.;
            super::grid::wrapped_lines(window, &text, &style, width.max(1.)).max(1) as f32
        };
        let at = match (edit.surface(), cell) {
            (Some(neo_ui::grid::EditSurface::Cell), Some(cell)) => {
                let extra = (lines(cell, window) - 1.) * f32::from(cell.size.height);
                cell.bottom_left() + point(px(0.), px(extra + 3.))
            }
            (_, Some(cell)) => point(cell.origin.x, sheet.origin.y + px(2.)),
            (_, None) => sheet.origin + point(px(48.), px(2.)),
        };
        let theme = cx.theme();
        Some(
            deferred(
                anchored().position(at).child(
                    v_flex()
                        .id("function-hint")
                        .test_support()
                        .px_2()
                        .py_1()
                        .gap_0p5()
                        .max_w(px(520.))
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .shadow_md()
                        .text_xs()
                        .child(h_flex().flex_wrap().children(parts))
                        .child(div().text_color(theme.muted_foreground).child(help.summary)),
                ),
            )
            .into_any_element(),
        )
    }

    /// 公式's groups: 函数库 and 公式审核.
    pub(super) fn formula_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let shown = self.sheet_grid(cx).show_formulas;
        let book = cx.entity().downgrade();
        let auto_sum = Button::new("auto-sum")
            .ghost()
            .compact()
            .icon(IconName::Sigma)
            .label("自动求和")
            .tooltip("自动求和 (Alt+=)：在所选单元格后显示它们的和")
            .dropdown_menu(move |menu, _, _| {
                SUMS.iter().fold(menu, |menu, (function, label)| {
                    let book = book.clone();
                    menu.item(MenuItem::new(*label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.auto_sum(function, window, cx));
                    }))
                })
            });
        let library = |id: &'static str, label: &'static str, categories: &'static [Category]| {
            let book = cx.entity().downgrade();
            Button::new(id)
                .ghost()
                .compact()
                .label(label)
                .tooltip(format!("{label}：插入这一类函数"))
                .dropdown_menu(move |menu, _, _| {
                    categories
                        .iter()
                        .flat_map(|category| functions_in(Some(*category)))
                        .fold(menu, |menu, help| {
                            let book = book.clone();
                            menu.item(MenuItem::new(help.name).on_click(move |_, window, cx| {
                                let _ = book.update(cx, |this, cx| {
                                    this.insert_function(help.name, window, cx)
                                });
                            }))
                        })
                })
        };
        let insert = Button::new("insert-function")
            .ghost()
            .compact()
            .icon(IconName::SquareFunction)
            .label("插入函数")
            .tooltip("插入函数 (Shift+F3)：按说明或类别找函数")
            .on_click(cx.listener(|this, _, window, cx| this.ask_insert_function(window, cx)));
        let functions = RibbonGroup::new("function-library", "函数库")
            .icon(IconName::SquareFunction)
            .fold_order(1)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(insert))
                    .child(ribbon_row().child(auto_sum))
                    .child(ribbon_row().child(library(
                        "functions-math",
                        "数学和三角函数",
                        &[Category::Math],
                    ))),
            )
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(library(
                        "functions-logical",
                        "逻辑",
                        &[Category::Logical],
                    )))
                    .child(ribbon_row().child(library("functions-text", "文本", &[Category::Text])))
                    .child(ribbon_row().child(library(
                        "functions-date",
                        "日期和时间",
                        &[Category::DateTime],
                    ))),
            )
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(library(
                        "functions-lookup",
                        "查找与引用",
                        &[Category::Lookup],
                    )))
                    .child(ribbon_row().child(library(
                        "functions-other",
                        "其他函数",
                        &[Category::Statistical, Category::Information],
                    ))),
            );
        let small = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .tooltip(tip)
        };
        let names =
            RibbonGroup::new("defined-names", "定义的名称")
                .icon(IconName::Tag)
                .fold_order(2)
                .child(
                    ribbon_rows()
                        .child(
                            ribbon_row().child(
                                small(
                                    "name-manager",
                                    IconName::BookOpen,
                                    "名称管理器",
                                    "名称管理器 (Ctrl+F3)：查看和删除定义的名称",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.ask_name_manager(window, cx),
                                )),
                            ),
                        )
                        .child(
                            ribbon_row().child(
                                small(
                                    "define-name",
                                    IconName::Tag,
                                    "定义名称",
                                    "定义名称：给所选单元格起一个名称，在公式里用",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.ask_define_name(window, cx),
                                )),
                            ),
                        ),
                );
        let auditing = RibbonGroup::new("formula-auditing", "公式审核")
            .icon(IconName::Eye)
            .fold_order(3)
            .child(
                ribbon_rows().child(
                    ribbon_row().child(
                        Button::new("show-formulas")
                            .ghost()
                            .compact()
                            .icon(IconName::Eye)
                            .label("显示公式")
                            .tooltip("显示公式 (Ctrl+`)：在单元格里显示公式，而不是结果")
                            .selected(shown)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_show_formulas(window, cx)
                            })),
                    ),
                ),
            );
        vec![functions, names, auditing]
    }

    fn insert_function_action(
        &mut self,
        _: &InsertFunction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_insert_function(window, cx);
    }

    fn auto_sum_action(&mut self, _: &AutoSum, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_sum("SUM", window, cx);
    }

    fn show_formulas_action(
        &mut self,
        _: &ShowFormulas,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_show_formulas(window, cx);
    }

    pub(super) fn formula_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::insert_function_action))
            .on_action(cx.listener(Self::auto_sum_action))
            .on_action(cx.listener(Self::show_formulas_action))
    }
}

/// The 插入函数 dialog.
struct InsertFunctionForm {
    search: Entity<InputState>,
    /// `None` for 全部.
    category: Option<Category>,
    chosen: Option<&'static FunctionHelp>,
    _typed: Subscription,
}

impl InsertFunctionForm {
    /// The functions the search and the category leave: by name, or by
    /// words of what they do.
    fn listed(&self, cx: &App) -> Vec<&'static FunctionHelp> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        // The name itself first, then names that start with it, then
        // those that hold it, then what they do.
        let rank = |help: &FunctionHelp| -> Option<u8> {
            let name = help.name.to_lowercase();
            if query.is_empty() || name == query {
                Some(0)
            } else if name.starts_with(&query) {
                Some(1)
            } else if name.contains(&query) {
                Some(2)
            } else if help.summary.contains(query.as_str())
                || query
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .all(|c| help.summary.contains(c))
            {
                Some(3)
            } else {
                None
            }
        };
        let mut listed: Vec<(u8, &'static FunctionHelp)> = functions_in(self.category)
            .filter_map(|help| Some((rank(help)?, help)))
            .collect();
        listed.sort_by_key(|(rank, _)| *rank);
        listed.into_iter().map(|(_, help)| help).collect()
    }
}

impl Render for InsertFunctionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let listed = self.listed(cx);
        let chosen = self
            .chosen
            .filter(|chosen| listed.iter().any(|help| help.name == chosen.name))
            .or_else(|| listed.first().copied());
        self.chosen = chosen;
        let categories = std::iter::once("全部")
            .chain(Category::ALL.iter().map(|category| category.label()))
            .fold(Segmented::new("function-category").small(), |row, label| {
                row.child(label)
            })
            .selected_index(
                self.category
                    .and_then(|category| Category::ALL.iter().position(|c| *c == category))
                    .map_or(0, |at| at + 1),
            )
            .on_click({
                let form = form.clone();
                move |at, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.category = at.checked_sub(1).map(|at| Category::ALL[at]);
                        cx.notify();
                    });
                }
            });
        let theme = cx.theme();
        let rows = listed.iter().enumerate().map(|(at, help)| {
            let help = *help;
            let form = form.clone();
            let on = chosen.is_some_and(|chosen| chosen.name == help.name);
            div()
                .id(ElementId::NamedInteger("function-item".into(), at as u64))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .text_sm()
                .when(on, |row| {
                    row.bg(theme.accent).text_color(theme.accent_foreground)
                })
                .hover(|row| row.bg(theme.muted))
                .cursor_pointer()
                .child(help.name)
                .on_click(move |_, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.chosen = Some(help);
                        cx.notify();
                    });
                })
        });
        let about = chosen.map(|help| {
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child(help.syntax()),
                )
                .child(div().text_sm().child(help.summary))
        });
        fields()
            .child(
                field()
                    .label("搜索函数")
                    .child(Input::new(&self.search).accessibility_label("搜索函数")),
            )
            .child(field().label("选择类别").child(categories))
            .child(
                field().label("选择函数").child(
                    div()
                        .id("function-list")
                        .h(px(200.))
                        .overflow_y_scroll()
                        .border_1()
                        .border_color(theme.border)
                        .rounded_md()
                        .p_1()
                        .child(v_flex().children(rows))
                        .when(listed.is_empty(), |list| {
                            list.child(
                                div()
                                    .p_2()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child("没有找到合适的函数。"),
                            )
                        }),
                ),
            )
            .children(about.map(|about| field().child(about)))
    }
}

/// The keys of 公式: Shift+F3, Alt+= and Ctrl+`.
pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("shift-f3", InsertFunction, context),
        KeyBinding::new("alt-=", AutoSum, context),
        KeyBinding::new("ctrl-`", ShowFormulas, context),
    ]);
}

#[cfg(test)]
mod rules {
    use super::*;

    #[::core::prelude::v1::test]
    fn auto_sum_takes_the_numbers_above_or_else_to_the_left() {
        let values = |at: CellRef| match (at.row, at.col) {
            (0, 1) => Value::Text("一月".into()),
            (1..=4, 1) => Value::Number(1.0),
            (6, 0) => Value::Number(2.0),
            (6, 1) => Value::Number(3.0),
            _ => Value::Empty,
        };
        // B6, under B2:B5.
        assert_eq!(
            sum_range(values, CellRef::new(5, 1)),
            Some("B2:B5".parse().unwrap())
        );
        // B7 is a number: from C7, the numbers to its left.
        assert_eq!(
            sum_range(values, CellRef::new(6, 2)),
            Some("A7:B7".parse().unwrap())
        );
        // Under the heading alone there is nothing to add up.
        assert_eq!(sum_range(values, CellRef::new(1, 3)), None);
    }
}
