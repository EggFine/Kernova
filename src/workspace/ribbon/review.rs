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
            group("compare-documents", "比较", IconName::FileText).child(workspace_button(
                "compare-and-merge",
                IconName::FileText,
                "比较并合并",
                "比较正文，将差异作为修订插入",
                cx,
                Self::compare_file,
            )),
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

impl Workspace {
    fn compare_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reader = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择修订后的文档".into()),
        });
        let original = self.editor.read(cx).document().clone();
        let revision = self.editor.read(cx).revision();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reader.await else {
                return;
            };
            let Some(path) = paths.first().cloned() else {
                return;
            };
            let baseline = original.clone();
            let result = cx
                .background_spawn(async move {
                    let (_, file) = kernova_format::open(&path).map_err(|e| e.to_string())?;
                    kernova_document::compare::Comparison::between(&baseline, &file.document)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                let notice = match result {
                    Err(e) => Toast::warning(e),
                    Ok(_)
                        if this.editor.read(cx).revision() != revision
                            || this.editor.read(cx).document() != &original =>
                    {
                        Toast::warning("当前文档已改变，请重新比较。")
                    }
                    Ok(plan) if plan.count() == 0 => Toast::info(format!(
                        "未发现可合并的正文差异。已跳过 {} 处对象或表格结构。",
                        plan.protected
                    )),
                    Ok(plan) => match this
                        .editor
                        .update(cx, |ed, cx| ed.merge_comparison(&plan, w, cx))
                    {
                        Ok(()) => Toast::info(format!(
                            "已生成 {} 处正文修订，可逐条接受或拒绝。跳过 {} 处对象或表格结构。",
                            plan.count(),
                            plan.protected
                        )),
                        Err(error) => Toast::error(error.to_string()),
                    },
                };
                this.notify(notice, w, cx);
            });
        })
        .detach();
    }
}
