//! 表布局, the tab Word shows while the cursor is in a table: 行和列, 合并,
//! 数据, and 边框, which Word keeps on 表设计, a tab Kernova does not have.

use super::group;
use crate::workspace::Workspace;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::*;
use kernova_editor::{Formatting, TableCommand};
use neo_ui::Button;
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};

impl Workspace {
    fn table_listener(
        &self,
        command: TableCommand,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            this.editor
                .update(cx, |editor, cx| editor.table_command(command, window, cx));
            this.focus_editor(window, cx);
        })
    }

    fn table_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        tooltip: &'static str,
        command: TableCommand,
        cx: &mut Context<Self>,
    ) -> RibbonButton {
        RibbonButton::new(id, icon, label)
            .tooltip(tooltip)
            .on_click(self.table_listener(command, cx))
    }

    fn small_table_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        command: TableCommand,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .compact()
            .icon(icon)
            .label(label)
            .on_click(self.table_listener(command, cx))
    }

    pub(super) fn table_groups(
        &mut self,
        formatting: &Formatting,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let place = formatting.table;
        let header = place.is_some_and(|place| place.header);
        let borders = place.is_none_or(|place| place.borders);
        let spans = place.is_some_and(|place| place.spans_cells);
        let merged = place.is_some_and(|place| place.merged);
        let editor = self.editor.clone();
        let delete = RibbonButton::new("table-delete", IconName::Grid2x2X, "删除")
            .caret()
            .tooltip("删除行、列或整个表格")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, command: TableCommand| {
                    let editor = editor.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        editor.update(cx, |editor, cx| {
                            editor.table_command(command, window, cx);
                            window.focus(&editor.focus_handle(cx), cx);
                        });
                    })
                };
                menu.item(item("删除行", TableCommand::DeleteRows))
                    .item(item("删除列", TableCommand::DeleteColumns))
                    .item(item("删除表格", TableCommand::DeleteTable).danger())
            });
        vec![
            group("rows-columns", "行和列", IconName::Rows3)
                .child(delete)
                .child(self.table_button(
                    "insert-row-above",
                    IconName::BetweenHorizontalStart,
                    "在上方插入",
                    "在上方插入行",
                    TableCommand::InsertRowAbove,
                    cx,
                ))
                .child(
                    // As Word stacks them: below, left and right, three high.
                    ribbon_rows()
                        .child(ribbon_row().child(self.small_table_button(
                            "insert-row-below",
                            IconName::BetweenHorizontalEnd,
                            "在下方插入",
                            TableCommand::InsertRowBelow,
                            cx,
                        )))
                        .child(ribbon_row().child(self.small_table_button(
                            "insert-column-left",
                            IconName::BetweenVerticalStart,
                            "在左侧插入",
                            TableCommand::InsertColumnLeft,
                            cx,
                        )))
                        .child(ribbon_row().child(self.small_table_button(
                            "insert-column-right",
                            IconName::BetweenVerticalEnd,
                            "在右侧插入",
                            TableCommand::InsertColumnRight,
                            cx,
                        ))),
                ),
            group("merge", "合并", IconName::TableCellsMerge).child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            self.small_table_button(
                                "merge-cells",
                                IconName::TableCellsMerge,
                                "合并单元格",
                                TableCommand::MergeCells,
                                cx,
                            )
                            .disabled(!spans)
                            .tooltip(if spans {
                                "把选中的单元格合并为一个"
                            } else {
                                "选中几个单元格后才能合并"
                            }),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            self.small_table_button(
                                "split-cell",
                                IconName::TableCellsSplit,
                                "拆分单元格",
                                TableCommand::SplitCell,
                                cx,
                            )
                            .disabled(!merged)
                            .tooltip(if merged {
                                "把合并的单元格拆回原样"
                            } else {
                                "光标在合并过的单元格里才能拆分"
                            }),
                        ),
                    ),
            ),
            group("data", "数据", IconName::PanelTop).child(
                self.table_button(
                    "repeat-header",
                    IconName::PanelTop,
                    "重复标题行",
                    "将所选的行标记为标题行，表格跨页时每页都重复",
                    TableCommand::ToggleHeaderRows,
                    cx,
                )
                .selected(header),
            ),
            group("borders", "边框", IconName::Grid3x3).child(
                self.table_button(
                    "table-borders",
                    IconName::Grid3x3,
                    "边框",
                    "显示或去掉表格的边框",
                    TableCommand::ToggleBorders,
                    cx,
                )
                .selected(borders),
            ),
        ]
    }
}
