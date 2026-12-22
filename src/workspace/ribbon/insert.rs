//! 插入: 页面, 表格, 插图, 链接 and 页眉和页脚, as Word lays them out.

use super::home::workspace_button;
use super::{EditorCommand, Small, group};
use crate::workspace::{InsertLink, InsertPicture, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kernova_editor::Formatting;
use neo_ui::Popover;
use neo_ui::ribbon::{RibbonButton, RibbonGroup};

/// The rows and columns the insert-table grid offers, as Word's does.
const TABLE_GRID: (usize, usize) = (8, 10);

impl Workspace {
    pub(super) fn insert_groups(
        &mut self,
        formatting: &Formatting,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let page_break: EditorCommand = |e, w, cx| e.insert_page_break_action(w, cx);
        vec![
            group("pages", "页面", IconName::FilePlus).child(self.large_button(
                Small {
                    id: "insert-page-break",
                    icon: IconName::SeparatorHorizontal,
                    label: "分页",
                    tooltip: "插入分页符 (Ctrl+Enter)",
                },
                page_break,
                cx,
            )),
            group("tables", "表格", IconName::Table).child(self.table_picker(formatting, cx)),
            group("illustrations", "插图", IconName::Image).child(workspace_button(
                "insert-picture",
                IconName::ImagePlus,
                "图片",
                "插入图片…",
                cx,
                |this, window, cx| this.choose_picture(&InsertPicture, window, cx),
            )),
            group("links", "链接", IconName::Link).child(workspace_button(
                "insert-link",
                IconName::Link,
                "链接",
                "添加超链接 (Ctrl+K)",
                cx,
                |this, window, cx| this.insert_link(&InsertLink, window, cx),
            )),
            self.page_text_group(cx),
        ]
    }

    /// The insert-table button and its grid: pointing at a square picks a
    /// table that size, clicking inserts it.
    fn table_picker(&self, formatting: &Formatting, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.format.table_picker_open;
        let (rows, columns) = self.format.table_size;
        let theme = cx.theme();
        let squares = (0..TABLE_GRID.0).map(|row| {
            h_flex()
                .gap(px(2.))
                .children((0..TABLE_GRID.1).map(|column| {
                    let size = (row + 1, column + 1);
                    let picked = row < rows && column < columns;
                    KitButton::new(ElementId::NamedInteger(
                        "table-size".into(),
                        (row * TABLE_GRID.1 + column) as u64,
                    ))
                    .ghost()
                    .p_0()
                    .size(px(16.))
                    .child(
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(if picked { theme.primary } else { theme.border })
                            .bg(if picked {
                                theme.primary.opacity(0.25)
                            } else {
                                theme.background
                            }),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.format.table_size != size {
                            this.format.table_size = size;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.format.table_picker_open = false;
                        this.format.table_size = (0, 0);
                        this.editor.update(cx, |editor, cx| {
                            editor.insert_table(size.0, size.1, window, cx)
                        });
                        this.focus_editor(window, cx);
                    }))
                }))
        });
        let title = if rows == 0 {
            "插入表格".to_owned()
        } else {
            format!("{rows} 行 × {columns} 列")
        };
        Popover::new("insert-table")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.format.table_picker_open = *open;
                this.format.table_size = (0, 0);
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("insert-table-button", IconName::Table, "表格")
                    .caret()
                    .tooltip(if formatting.table.is_some() {
                        "表格里不能再插入表格"
                    } else {
                        "添加表格"
                    })
                    .disabled(formatting.table.is_some())
                    .selected(open),
            )
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(div().pb_1().text_sm().child(title))
                    .children(squares),
            )
    }
}
