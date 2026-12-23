//! 定义的名称, as Excel has them: the name box goes to a name, or names
//! the selection with a new one; 定义名称 and 名称管理器 (Ctrl+F3).

use super::WorkbookWindow;
use super::grid::{to_cell, to_cell_range};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::formula::{Addr, Area, Expr, Reference};
use kernova_sheet::is_valid_name;
use neo_ui::grid::GridSelection;
use neo_ui::{Button, Dialog, DialogFooter, Input, field, fields};

actions!(kernova_workbook_names, [NameManager]);

impl WorkbookWindow {
    /// The selection as a defined name refers to it: `销售!$B$2:$B$5`.
    pub(super) fn selection_reference(&self, cx: &App) -> String {
        let range = to_cell_range(self.grid.read(cx).selection().last());
        let addr = |at: kernova_sheet::CellRef| Addr {
            row: at.row,
            col: at.col,
            row_abs: true,
            col_abs: true,
        };
        let area = if range.len() == 1 {
            Area::Cell(addr(range.start))
        } else {
            Area::Range(addr(range.start), addr(range.end))
        };
        Expr::Ref(Reference::new(
            Some(self.sheet_grid(cx).current_sheet().name().to_owned()),
            area,
        ))
        .to_text()
    }

    /// The name box: a defined name selects its cells, a reference goes
    /// there, and a name not yet defined names the selection, as in Excel.
    pub(super) fn name_box_go_to(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let text = text.trim();
        let workbook = &self.sheet_grid(cx).workbook;
        if let Some((sheet, range)) = workbook.name_range(text) {
            if !self.select_sheet(sheet, window, cx) {
                return Ok(());
            }
            let (start, end) = (to_cell(range.start), to_cell(range.end));
            self.grid.update(cx, |grid, cx| {
                grid.set_selection(GridSelection::range(start, end), cx);
                grid.scroll_to(start, cx);
            });
            cx.notify();
            return Ok(());
        }
        if workbook.defined_name(text).is_some() {
            return Err(format!("名称“{text}”不是指向单元格的引用。").into());
        }
        match self.go_to_reference(text, window, cx) {
            Ok(()) => Ok(()),
            Err(_) if is_valid_name(text) => {
                let refers_to = self.selection_reference(cx);
                self.define_name(text, Some(&refers_to), window, cx)
            }
            Err(error) => Err(error),
        }
    }

    /// Defines a name, or removes it with `None`, in one undoable edit.
    pub(super) fn define_name(
        &mut self,
        name: &str,
        refers_to: Option<&str>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let result = book.edit(|tx| tx.define_name(name, refers_to, sheet));
            cx.notify();
            result
        });
        cx.notify();
        result.map_err(|error| error.to_string().into())
    }

    /// 定义名称: a name for the selection, or for what is typed.
    pub(super) fn ask_define_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let refers_to = format!("={}", self.selection_reference(cx));
        // As Excel does, the heading over the selection suggests a name.
        let sheet = self.sheet_grid(cx).sheet;
        let range = to_cell_range(self.grid.read(cx).selection().last());
        let suggested = range
            .start
            .row
            .checked_sub(1)
            .map(|row| {
                self.sheet_grid(cx)
                    .workbook
                    .display(sheet, kernova_sheet::CellRef::new(row, range.start.col))
            })
            .filter(|heading| is_valid_name(heading))
            .unwrap_or_default();
        let form = cx.new(|cx| NameForm {
            name: cx.new(|cx| InputState::new(window, cx).default_value(suggested)),
            refers_to: cx.new(|cx| InputState::new(window, cx).default_value(refers_to)),
            error: None,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let (name, refers_to) = {
                        let form = form.read(cx);
                        (
                            form.name.read(cx).value().trim().to_owned(),
                            form.refers_to.read(cx).value().trim().to_owned(),
                        )
                    };
                    let result = book
                        .update(cx, |this, cx| {
                            if this.sheet_grid(cx).workbook.defined_name(&name).is_some() {
                                return Err(SharedString::from(format!(
                                    "名称“{name}”已经有了。请换一个名称，或在名称管理器里删除原来的。"
                                )));
                            }
                            this.define_name(&name, Some(&refers_to), window, cx)
                        })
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
            dialog
                .title("新建名称")
                .w(px(440.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-name").child(
                        Button::new("apply-name")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// 名称管理器 (Ctrl+F3): the names, what each refers to, and deleting
    /// them.
    pub(super) fn ask_name_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let book = cx.entity().downgrade();
        let manager = cx.new(|_| NameManagerView { book });
        Dialog::open(window, cx, move |dialog, _, _| {
            dialog
                .title("名称管理器")
                .w(px(560.))
                .child(manager.clone())
                .footer(DialogFooter::new().cancel("close-names"))
        });
    }

    fn name_manager_action(
        &mut self,
        _: &NameManager,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_name_manager(window, cx);
    }

    pub(super) fn name_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::name_manager_action))
    }
}

struct NameForm {
    name: Entity<InputState>,
    refers_to: Entity<InputState>,
    error: Option<SharedString>,
}

impl Render for NameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .child(
                field()
                    .label("名称")
                    .child(Input::new(&self.name).accessibility_label("名称")),
            )
            .child(
                field()
                    .label("引用位置")
                    .child(Input::new(&self.refers_to).accessibility_label("引用位置")),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

/// 名称管理器's list, read from the window each time it draws.
struct NameManagerView {
    book: WeakEntity<WorkbookWindow>,
}

impl Render for NameManagerView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(book) = self.book.upgrade() else {
            return div().into_any_element();
        };
        let names: Vec<(String, String)> = book
            .read(cx)
            .sheet_grid(cx)
            .workbook
            .names()
            .map(|defined| (defined.name.clone(), format!("={}", defined.refers_to)))
            .collect();
        let theme = cx.theme();
        let header = h_flex()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(div().w(px(150.)).child("名称"))
            .child(div().flex_1().child("引用位置"));
        let rows = names.iter().enumerate().map(|(at, (name, refers_to))| {
            let remove = {
                let book = self.book.clone();
                let name = name.clone();
                Button::new(ElementId::NamedInteger("delete-name".into(), at as u64))
                    .ghost()
                    .small()
                    .label("删除")
                    .on_click(move |_, window, cx| {
                        let _ =
                            book.update(cx, |this, cx| this.define_name(&name, None, window, cx));
                    })
            };
            h_flex()
                .px_2()
                .py_1()
                .gap_2()
                .border_t_1()
                .border_color(theme.border)
                .text_sm()
                .child(div().w(px(150.)).truncate().child(name.clone()))
                .child(div().flex_1().truncate().child(refers_to.clone()))
                .child(remove)
        });
        let new = {
            let book = self.book.clone();
            Button::new("new-name")
                .small()
                .label("新建…")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = book.update(cx, |this, cx| this.ask_define_name(window, cx));
                })
        };
        v_flex()
            .gap_2()
            .child(h_flex().child(new))
            .child(
                div()
                    .id("name-list")
                    .h(px(220.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(theme.border)
                    .rounded_md()
                    .child(v_flex().child(header).children(rows))
                    .when(names.is_empty(), |list| {
                        list.child(
                            div()
                                .p_2()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("这个工作簿还没有定义名称。"),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// Ctrl+F3 opens 名称管理器.
pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "ctrl-f3",
        NameManager,
        Some(super::CONTEXT),
    )]);
}
