//! 审阅: 批注, as Word has it, and then 修订 and 更改.

use super::home::workspace_button;
use super::{Small, group};
use crate::workspace::{NewComment, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use neo_ui::ribbon::{RibbonGroup, RibbonSplitButton, ribbon_row, ribbon_rows};
use neo_ui::{Menu, MenuItem, Toast};

impl Workspace {
    pub(super) fn review_groups(&mut self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let editor = self.editor.read(cx);
        let can_comment = editor.can_comment();
        let has_any = !editor.comment_threads().is_empty();
        let active = editor.active_comment();
        let shows = editor.shows_comments();
        let step = |id, icon, label, tooltip, forward: bool, cx: &mut Context<Self>| {
            let small = Small {
                id,
                icon,
                label,
                tooltip,
            };
            let button = self.labelled_button(small, cx, |_, _, _| {});
            button
                .disabled(!has_any)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.comments
                        .update(cx, |comments, cx| comments.step(forward, window, cx));
                    this.focus_editor(window, cx);
                }))
        };
        let steps = ribbon_rows()
            .child(ribbon_row().child(step(
                "previous-comment",
                IconName::ArrowUp,
                "上一条",
                "上一条批注",
                false,
                cx,
            )))
            .child(ribbon_row().child(step(
                "next-comment",
                IconName::ArrowDown,
                "下一条",
                "下一条批注",
                true,
                cx,
            )));
        let workspace = cx.weak_entity();
        let remove = RibbonSplitButton::new("delete-comment", IconName::MessageSquareX, "删除")
            .large()
            .tooltip(match active {
                Some(_) => "删除光标所在的批注",
                None => "把光标放进有批注的文字里，再删除它的批注",
            })
            .arrow_label("更多删除选项")
            .disabled(!has_any)
            .on_click(cx.listener(|this, _, window, cx| this.delete_comment(window, cx)))
            .menu(move |menu: Menu, _, _| {
                let on_workspace = |f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                    let workspace = workspace.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ = workspace.update(cx, |this, cx| f(this, window, cx));
                    }
                };
                menu.item(
                    MenuItem::new("删除这条批注")
                        .disabled(active.is_none())
                        .on_click(on_workspace(Workspace::delete_comment)),
                )
                .item(
                    MenuItem::new("删除文档中的所有批注")
                        .danger()
                        .on_click(on_workspace(Workspace::delete_all_comments)),
                )
            });
        vec![
            group("comments", "批注", IconName::MessageSquareText)
                .child(
                    workspace_button(
                        "new-comment",
                        IconName::MessageSquarePlus,
                        "新建批注",
                        if can_comment {
                            "新建批注 (Ctrl+Alt+M)：给选中的文字写批注，没有选中就给光标所在的词写"
                        } else {
                            "页眉和页脚里不能写批注"
                        },
                        cx,
                        |this, window, cx| this.new_comment(&NewComment, window, cx),
                    )
                    .disabled(!can_comment),
                )
                .child(remove)
                .child(steps)
                .child(
                    workspace_button(
                        "show-comments",
                        IconName::MessageSquare,
                        "显示批注",
                        if shows {
                            "显示批注：正在显示，点一下隐藏"
                        } else {
                            "显示批注：已隐藏，点一下显示"
                        },
                        cx,
                        |this, window, cx| {
                            this.editor.update(cx, |editor, cx| {
                                let shows = editor.shows_comments();
                                editor.show_comments(!shows, cx)
                            });
                            this.focus_editor(window, cx);
                        },
                    )
                    .selected(shows),
                ),
            self.tracking_group(cx),
            self.changes_group(cx),
        ]
    }

    /// Removes the comment on the text the cursor is in.
    pub(in crate::workspace) fn delete_comment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.editor.read(cx).active_comment() {
            Some(id) => self
                .comments
                .update(cx, |comments, cx| comments.remove(id, window, cx)),
            None => self.notify(
                Toast::info("先把光标放进有批注的文字里，或者点一下批注的卡片。"),
                window,
                cx,
            ),
        }
        self.focus_editor(window, cx);
    }

    fn delete_all_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.remove_all_comments(window, cx));
        self.focus_editor(window, cx);
    }
}
