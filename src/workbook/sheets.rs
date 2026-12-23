//! What Excel's menu of a sheet's tab does: 插入, 删除, 重命名, 移动或复制,
//! 工作表标签颜色, 隐藏 and 取消隐藏.

use super::WorkbookWindow;
use crate::colours;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::{EditError, SheetId, Tx};
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, Menu, MenuItem, Select, SelectOption, Toast, field,
    fields,
};

impl WorkbookWindow {
    /// The sheets with their names: those shown, or those hidden.
    fn sheets_that(&self, hidden: bool, cx: &App) -> Vec<(SheetId, SharedString)> {
        self.sheet_grid(cx)
            .workbook
            .sheets()
            .iter()
            .filter(|sheet| sheet.hidden() == hidden)
            .map(|sheet| (sheet.id(), sheet.name().to_owned().into()))
            .collect()
    }

    /// The menu of a sheet's tab.
    pub(super) fn sheet_menu(
        book: &WeakEntity<Self>,
        sheet: SheetId,
        menu: Menu,
        cx: &App,
    ) -> Menu {
        let Some(this) = book.upgrade() else {
            return menu;
        };
        let this = this.read(cx);
        let alone = this.sheets_that(false, cx).len() == 1;
        let none_hidden = this.sheets_that(true, cx).is_empty();
        type Run = fn(&mut WorkbookWindow, SheetId, &mut Window, &mut Context<WorkbookWindow>);
        let item = |label: &'static str, run: Run| {
            let book = book.clone();
            MenuItem::new(label).on_click(move |_, window, cx| {
                let _ = book.update(cx, |this, cx| run(this, sheet, window, cx));
            })
        };
        menu.item(item("插入工作表", |this, sheet, window, cx| {
            let sheets = this.sheet_grid(cx).workbook.sheets();
            let at = sheets.iter().position(|kept| kept.id() == sheet);
            this.commit_typing(window, cx);
            this.add_sheet_at(at, window, cx)
        }))
        .item(item("删除", Self::delete_sheet).disabled(alone))
        .item(item("重命名", |this, sheet, _, cx| {
            this.renaming = Some(sheet.0);
            cx.notify();
        }))
        .item(item("移动或复制…", Self::ask_move_or_copy))
        .separator()
        .item(item("工作表标签颜色…", Self::ask_tab_colour))
        .separator()
        .item(item("隐藏", Self::hide_sheet).disabled(alone))
        .item(
            item("取消隐藏…", |this, _, window, cx| {
                this.ask_unhide_sheets(window, cx)
            })
            .disabled(none_hidden),
        )
    }

    /// Changes the sheets, and shows the one that the change made active or
    /// that `f` gives.
    pub(super) fn edit_sheets(
        &mut self,
        failed: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<Option<SheetId>, EditError>,
    ) {
        self.commit_typing(window, cx);
        let result = self.grid.update(cx, |grid, cx| {
            let result = grid.delegate_mut().edit(f);
            cx.notify();
            result
        });
        let book = self.sheet_grid(cx);
        let gone = |sheet: SheetId| {
            let sheet = book.workbook.sheet(sheet);
            sheet.is_none_or(|sheet| sheet.hidden())
        };
        let next = match &result {
            Ok(Some(sheet)) => Some(*sheet),
            _ if gone(book.sheet) => Some(book.workbook.active()),
            _ => None,
        };
        if let Some(next) = next {
            self.show_sheet(next, window, cx);
        }
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()).title(failed), window, cx);
        }
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// 删除, or Delete on the tab. Excel asks first, for it cannot take it
    /// back; Ctrl+Z does here.
    pub(super) fn delete_sheet(
        &mut self,
        sheet: SheetId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let book = self.sheet_grid(cx);
        // The sheet beside it is shown next, not the one the file opens on.
        let shown = book.sheet;
        let name = book
            .workbook
            .sheet(sheet)
            .map(|sheet| sheet.name().to_owned());
        let filled = book
            .workbook
            .sheet(sheet)
            .is_some_and(|sheet| sheet.used_range().is_some());
        let count = book.workbook.sheets().len();
        self.edit_sheets("无法删除", window, cx, |tx| {
            tx.set_active(shown)?;
            tx.delete_sheet(sheet)?;
            Ok(None)
        });
        let deleted = self.sheet_grid(cx).workbook.sheets().len() < count;
        if let Some(name) = name.filter(|_| deleted && filled) {
            let undo = if cfg!(target_os = "macos") {
                "Cmd+Z"
            } else {
                "Ctrl+Z"
            };
            let message = format!("已删除工作表“{name}”。按 {undo} 可以恢复。");
            self.notify(Toast::info(message), window, cx);
        }
    }

    fn hide_sheet(&mut self, sheet: SheetId, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.sheet_grid(cx).sheet;
        self.edit_sheets("无法隐藏", window, cx, |tx| {
            tx.set_active(shown)?;
            tx.set_sheet_hidden(sheet, true)?;
            Ok(None)
        });
    }

    /// Moves a sheet, or a copy of it, before another or to the end.
    pub(super) fn move_or_copy(
        &mut self,
        sheet: SheetId,
        before: Option<SheetId>,
        copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !copy {
            if before != Some(sheet) {
                self.move_sheet(sheet, before, cx);
            }
            self.focus_grid(window, cx);
            return;
        }
        let sheets = self.sheet_grid(cx).workbook.sheets();
        let at = before.and_then(|before| sheets.iter().position(|kept| kept.id() == before));
        self.edit_sheets("无法复制", window, cx, |tx| {
            tx.copy_sheet(sheet, at).map(Some)
        });
    }

    /// 移动或复制工作表: before which sheet, and whether as a copy.
    fn ask_move_or_copy(&mut self, sheet: SheetId, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let sheets = self.sheets_that(false, cx);
        let form = cx.new(|_| PlaceForm {
            sheets,
            before: Some(sheet),
            copy: false,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let (book, chosen) = (book.clone(), form.clone());
            let apply = move |window: &mut Window, cx: &mut App| {
                let (before, copy) = {
                    let form = chosen.read(cx);
                    (form.before, form.copy)
                };
                let _ = book.update(cx, |this, cx| {
                    this.move_or_copy(sheet, before, copy, window, cx)
                });
            };
            let ok = apply.clone();
            dialog
                .title("移动或复制工作表")
                .w(px(380.))
                .child(form.clone())
                .on_ok(move |_, window, cx| {
                    apply(window, cx);
                    true
                })
                .footer(DialogFooter::new().cancel("cancel-place").child(
                    Button::new("apply-place").primary().label("确定").on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            ok(window, cx);
                        },
                    ),
                ))
        });
    }

    /// 取消隐藏: the hidden sheets, to show some of them again.
    fn ask_unhide_sheets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let sheets = self.sheets_that(true, cx);
        // The first is chosen, as Excel's list has it.
        let form = cx.new(|_| HiddenForm {
            chosen: sheets
                .first()
                .map(|(sheet, _)| *sheet)
                .into_iter()
                .collect(),
            sheets,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let (book, chosen) = (book.clone(), form.clone());
            let apply = move |window: &mut Window, cx: &mut App| {
                let chosen = chosen.read(cx).chosen.clone();
                let _ = book.update(cx, |this, cx| {
                    let Some(first) = chosen.first().copied() else {
                        return;
                    };
                    this.edit_sheets("无法取消隐藏", window, cx, |tx| {
                        for sheet in &chosen {
                            tx.set_sheet_hidden(*sheet, false)?;
                        }
                        Ok(Some(first))
                    })
                });
            };
            let ok = apply.clone();
            dialog
                .title("取消隐藏工作表")
                .w(px(380.))
                .child(form.clone())
                .on_ok(move |_, window, cx| {
                    apply(window, cx);
                    true
                })
                .footer(
                    DialogFooter::new().cancel("cancel-unhide").child(
                        Button::new("apply-unhide")
                            .primary()
                            .label("确定")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                ok(window, cx);
                            }),
                    ),
                )
        });
    }

    /// 工作表标签颜色: a colour of the theme or another, or none.
    fn ask_tab_colour(&mut self, sheet: SheetId, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let workbook = &self.sheet_grid(cx).workbook;
        let palette = workbook.theme().palette();
        let now = workbook
            .sheet(sheet)
            .and_then(|sheet| sheet.props().tab_color);
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let book = book.clone();
            let menu = colours::menu("tab-colour-menu", "工作表标签颜色", palette, now, &[])
                .none("无颜色")
                .on_pick(move |hex, _, window, cx| {
                    let colour = hex.map(|hex| colours::picked(&palette, hex));
                    window.close_dialog(cx);
                    let _ = book.update(cx, |this, cx| {
                        this.edit_sheets("无法更改颜色", window, cx, |tx| {
                            tx.set_tab_color(sheet, colour)?;
                            Ok(None)
                        })
                    });
                });
            dialog
                .title("工作表标签颜色")
                .w(px(300.))
                .child(div().pt_3().child(menu))
                .footer(DialogFooter::new().cancel("cancel-tab-colour"))
        });
    }
}

/// Where a sheet, or its copy, is to go.
struct PlaceForm {
    sheets: Vec<(SheetId, SharedString)>,
    before: Option<SheetId>,
    copy: bool,
}

impl Render for PlaceForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options: std::rc::Rc<[SelectOption<Option<SheetId>>]> = self
            .sheets
            .iter()
            .map(|(sheet, name)| SelectOption::new(Some(*sheet), name.clone()))
            .chain([SelectOption::new(None, "（移至最后）")])
            .collect();
        // The dialog leaves less under its title than there is between
        // fields.
        fields()
            .pt_3()
            .child(
                field().label("下列选定工作表之前").child(
                    Select::new("place-before", options)
                        .selected(Some(self.before))
                        .accessibility_label("下列选定工作表之前")
                        .on_change(cx.listener(|form, before: &Option<SheetId>, _, cx| {
                            form.before = *before;
                            cx.notify();
                        })),
                ),
            )
            .child(
                field().child(
                    Checkbox::new("place-copy")
                        .label("建立副本")
                        .checked(self.copy)
                        .on_click(cx.listener(|form, on: &bool, _, cx| {
                            form.copy = *on;
                            cx.notify();
                        })),
                ),
            )
    }
}

/// Which of the hidden sheets to show again.
struct HiddenForm {
    sheets: Vec<(SheetId, SharedString)>,
    chosen: Vec<SheetId>,
}

impl Render for HiddenForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.sheets.iter().map(|(sheet, name)| {
            let sheet = *sheet;
            Checkbox::new(ElementId::NamedInteger("hidden-sheet".into(), sheet.0))
                .label(name.clone())
                .checked(self.chosen.contains(&sheet))
                .on_click(cx.listener(move |form, on: &bool, _, cx| {
                    form.chosen.retain(|chosen| *chosen != sheet);
                    if *on {
                        form.chosen.push(sheet);
                    }
                    cx.notify();
                }))
        });
        let list = v_flex().gap_2().children(rows);
        fields().pt_3().child(
            field().label("要取消隐藏的工作表").child(
                div()
                    .id("hidden-sheets")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .p_3()
                    .when(self.sheets.len() < 4, |list| list.min_h(px(96.)))
                    .child(list),
            ),
        )
    }
}
