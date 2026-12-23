//! 审阅: 修订 and 更改, as Word has them.

use super::home::workspace_button;
use super::{Small, group};
use crate::workspace::revisions::{markup_name, markup_told};
use crate::workspace::{TrackChanges, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;
use kernova_editor::Resolved;
use kernova_editor::layout::Markup;
use neo_ui::ribbon::{RibbonGroup, RibbonSplitButton, ribbon_row, ribbon_rows};
use neo_ui::{Button, DropdownMenu as _, Menu, MenuItem};

/// What a menu item does to the workspace.
type Command = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

fn on_workspace(
    workspace: &WeakEntity<Workspace>,
    command: Command,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<> {
    let workspace = workspace.clone();
    move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| command(this, window, cx));
    }
}

fn menu_button(id: &'static str, icon: IconName, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .compact()
        .icon(icon)
        .label(label)
        .child(Icon::new(IconName::ChevronDown).size(rems(0.75)))
}

impl Workspace {
    pub(super) fn tracking_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let editor = self.editor.read(cx);
        let is_on = editor.tracks_changes();
        let markup = editor.markup();
        let shows_comments = editor.shows_comments();
        let shows_formatting = editor.shows_formatting_changes();
        let workspace = cx.weak_entity();
        let views = menu_button("markup-menu", IconName::Eye, markup_name(markup))
            .accessibility_label(format!("显示方式：{}", markup_name(markup)))
            .tooltip("显示方式：修订怎样显示在文档里")
            .dropdown_menu(move |menu, _, _| {
                Markup::ALL.into_iter().fold(menu, |menu, shown| {
                    let workspace = workspace.clone();
                    let choice = MenuItem::new(markup_name(shown))
                        .description(markup_told(shown))
                        .checked(shown == markup)
                        .on_click(move |_, window, cx| {
                            let _ =
                                workspace.update(cx, |this, cx| this.set_markup(shown, window, cx));
                        });
                    menu.item(choice)
                })
            });
        let workspace = cx.weak_entity();
        let marks = menu_button("marks-menu", IconName::ListChecks, "显示标记")
            .tooltip("显示标记：页面右边显示哪些内容")
            .dropdown_menu(move |menu, _, _| {
                let comments: Command = |this, window, cx| {
                    this.editor.update(cx, |editor, cx| {
                        editor.show_comments(!editor.shows_comments(), cx)
                    });
                    this.focus_editor(window, cx);
                };
                let formatting: Command = |this, window, cx| {
                    this.editor.update(cx, |editor, cx| {
                        editor.show_formatting_changes(!editor.shows_formatting_changes(), cx)
                    });
                    this.focus_editor(window, cx);
                };
                menu.item(
                    MenuItem::new("批注")
                        .checked(shows_comments)
                        .on_click(on_workspace(&workspace, comments)),
                )
                .item(
                    MenuItem::new("格式更改")
                        .checked(shows_formatting)
                        .on_click(on_workspace(&workspace, formatting)),
                )
            });
        group("tracking", "修订", IconName::FilePenLine)
            .child(
                workspace_button(
                    "track-changes",
                    IconName::FilePenLine,
                    "修订",
                    match is_on {
                        true => "修订 (Ctrl+Shift+E)：正在记下每一处改动，点一下停止",
                        false => {
                            "修订 (Ctrl+Shift+E)：记下每一处改动是谁改的，以后可以逐处接受或拒绝"
                        }
                    },
                    cx,
                    |this, window, cx| this.track_changes(&TrackChanges, window, cx),
                )
                .selected(is_on),
            )
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(views))
                    .child(ribbon_row().child(marks)),
            )
    }

    pub(super) fn changes_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let editor = self.editor.read(cx);
        let has_any = !editor.tracked_changes().is_empty();
        let has_here = editor.has_changes_selected() || editor.change_here().is_some();
        let step = |small: Small, forward: bool, cx: &mut Context<Self>| {
            self.labelled_button(small, cx, |_, _, _| {})
                .disabled(!has_any)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.step_change(forward, window, cx);
                }))
        };
        let steps = ribbon_rows()
            .child(ribbon_row().child(step(
                Small {
                    id: "previous-change",
                    icon: IconName::ArrowUp,
                    label: "上一处",
                    tooltip: "上一处修订",
                },
                false,
                cx,
            )))
            .child(ribbon_row().child(step(
                Small {
                    id: "next-change",
                    icon: IconName::ArrowDown,
                    label: "下一处",
                    tooltip: "下一处修订",
                },
                true,
                cx,
            )));
        let accept = Words {
            id: "accept",
            icon: IconName::FileCheck,
            label: "接受",
            tooltip: "接受光标处或选中的修订，再到下一处",
            arrow: "更多接受选项",
            here: "接受此修订",
            all: "接受所有修订",
            all_and_stop: "接受所有修订并停止修订",
        };
        let reject = Words {
            id: "reject",
            icon: IconName::FileX,
            label: "拒绝",
            tooltip: "拒绝光标处或选中的修订，再到下一处",
            arrow: "更多拒绝选项",
            here: "拒绝此修订",
            all: "拒绝所有修订",
            all_and_stop: "拒绝所有修订并停止修订",
        };
        group("changes", "更改", IconName::FileCheck)
            .child(resolve_button(
                accept,
                resolvers::<true>(),
                (has_any, has_here),
                cx,
            ))
            .child(resolve_button(
                reject,
                resolvers::<false>(),
                (has_any, has_here),
                cx,
            ))
            .child(steps)
    }
}

/// What 接受 or 拒绝 and its menu say.
struct Words {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    tooltip: &'static str,
    arrow: &'static str,
    here: &'static str,
    all: &'static str,
    all_and_stop: &'static str,
}

/// What it does: the button, and each item of its menu.
struct Resolvers {
    here_and_on: Command,
    here: Command,
    all: Command,
    all_and_stop: Command,
}

fn resolvers<const ACCEPT: bool>() -> Resolvers {
    Resolvers {
        here_and_on: |this, window, cx| this.resolve_here(ACCEPT, window, cx),
        here: |this, window, cx| this.resolve(Resolved::Selected, ACCEPT, window, cx),
        all: |this, window, cx| this.resolve(Resolved::All, ACCEPT, window, cx),
        all_and_stop: |this, window, cx| this.resolve_all_and_stop(ACCEPT, window, cx),
    }
}

fn resolve_button(
    words: Words,
    does: Resolvers,
    (has_any, has_here): (bool, bool),
    cx: &mut Context<Workspace>,
) -> RibbonSplitButton {
    let workspace = cx.weak_entity();
    RibbonSplitButton::new(words.id, words.icon, words.label)
        .large()
        .tooltip(words.tooltip)
        .arrow_label(words.arrow)
        .disabled(!has_any)
        .on_click(cx.listener(move |this, _, window, cx| (does.here_and_on)(this, window, cx)))
        .menu(move |menu: Menu, _, _| {
            menu.item(
                MenuItem::new(words.here)
                    .disabled(!has_here)
                    .on_click(on_workspace(&workspace, does.here)),
            )
            .separator()
            .item(MenuItem::new(words.all).on_click(on_workspace(&workspace, does.all)))
            .item(
                MenuItem::new(words.all_and_stop)
                    .on_click(on_workspace(&workspace, does.all_and_stop)),
            )
        })
}
