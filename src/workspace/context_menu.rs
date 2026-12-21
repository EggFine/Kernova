//! The document's right-click menu, with what Word's has and Kernova can
//! do, in Word's order: cut, copy and the paste options, then 字体… and
//! 段落…, and 链接… or, on a link, editing, opening, copying and removing
//! it. In a table, the insert and delete submenus and merging and
//! splitting cells take the place of 字体… and 段落…, as in Word.
//!
//! A right-click away from the selection first puts the cursor there; on
//! it, the selection stays. Shift+F10 or the menu key opens it at the
//! cursor.

use super::{EditFont, EditParagraph, InsertLink, ShowContextMenu, Workspace};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use kernova_editor::actions as editor_actions;
use kernova_editor::{Editor, TableCommand};

/// The open menu: where it stands, and the menu itself.
pub(super) struct OpenMenu {
    at: Point<Pixels>,
    menu: Entity<PopupMenu>,
    _dismissed: Subscription,
}

/// What a menu item does to the editor.
type EditorCommand = fn(&mut Editor, &mut Window, &mut Context<Editor>);

impl Workspace {
    /// A right-click on the document, at `at` in window coordinates.
    pub(super) fn document_right_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = event.position;
        self.editor
            .update(cx, |editor, cx| editor.context_click(at, window, cx));
        self.open_context_menu(at, window, cx);
    }

    /// Shift+F10 or the menu key: the menu at the cursor.
    pub(super) fn show_context_menu(
        &mut self,
        _: &ShowContextMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(caret) = self.editor.read(cx).caret_bounds() else {
            return;
        };
        self.open_context_menu(caret.bottom_left(), window, cx);
    }

    fn open_context_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        let formatting = editor.formatting();
        let place = formatting.table;
        let collapsed = editor.selection().is_collapsed();
        let link = editor.link_here();
        let editor = self.editor.downgrade();
        let workspace = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            let on_editor = |label: &'static str, command: EditorCommand| {
                let editor = editor.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = editor.update(cx, |editor, cx| {
                        command(editor, window, cx);
                        window.focus(&editor.focus_handle(cx), cx);
                    });
                })
            };
            let on_workspace = |label: &'static str,
                                command: fn(
                &mut Workspace,
                &mut Window,
                &mut Context<Workspace>,
            )| {
                let workspace = workspace.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| command(this, window, cx));
                })
            };
            let table_editor = editor.clone();
            let table = move |label: &'static str, command: TableCommand| {
                let editor = table_editor.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = editor.update(cx, |editor, cx| {
                        editor.table_command(command, window, cx);
                        window.focus(&editor.focus_handle(cx), cx);
                    });
                })
            };
            let mut menu = menu
                .item(
                    on_editor("剪切 (Ctrl+X)", |e, w, cx| e.cut_action(w, cx)).disabled(collapsed),
                )
                .item(
                    on_editor("复制 (Ctrl+C)", |e, w, cx| e.copy_action(w, cx)).disabled(collapsed),
                )
                .label("粘贴选项:")
                .item(on_editor("保留源格式 (Ctrl+V)", |e, w, cx| {
                    e.paste_action(w, cx)
                }))
                .item(on_editor("只保留文本 (Ctrl+Shift+V)", |e, w, cx| {
                    e.paste_text_only(&editor_actions::PasteTextOnly, w, cx)
                }))
                .separator();
            menu = match place {
                Some(place) => {
                    let insert = table.clone();
                    let delete = table.clone();
                    menu.submenu("插入", window, cx, move |menu, _, _| {
                        menu.item(insert("在左侧插入列", TableCommand::InsertColumnLeft))
                            .item(insert("在右侧插入列", TableCommand::InsertColumnRight))
                            .item(insert("在上方插入行", TableCommand::InsertRowAbove))
                            .item(insert("在下方插入行", TableCommand::InsertRowBelow))
                    })
                    .submenu("删除", window, cx, move |menu, _, _| {
                        menu.item(delete("删除行", TableCommand::DeleteRows))
                            .item(delete("删除列", TableCommand::DeleteColumns))
                    })
                    .item(
                        table("合并单元格", TableCommand::MergeCells).disabled(!place.spans_cells),
                    )
                    .item(table("拆分单元格", TableCommand::SplitCell).disabled(!place.merged))
                }
                None => menu
                    .item(on_workspace("字体… (Ctrl+D)", |this, window, cx| {
                        this.edit_font(&EditFont, window, cx)
                    }))
                    .item(on_workspace("段落…", |this, window, cx| {
                        this.edit_paragraph(&EditParagraph, window, cx)
                    })),
            };
            menu = menu.separator();
            match &link {
                Some(_) => menu
                    .item(on_workspace(
                        "编辑超链接… (Ctrl+K)",
                        |this, window, cx| this.insert_link(&InsertLink, window, cx),
                    ))
                    .item(on_editor("打开超链接", |e, _, cx| {
                        e.open_link_here(cx)
                    }))
                    .item(on_editor("复制超链接", |e, _, cx| {
                        e.copy_link_here(cx)
                    }))
                    .item(on_editor("取消超链接", |e, w, cx| {
                        e.remove_link_here(w, cx)
                    })),
                None => menu.item(on_workspace("链接… (Ctrl+K)", |this, window, cx| {
                    this.insert_link(&InsertLink, window, cx)
                })),
            }
        });
        let dismissed = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.context_menu = None;
            this.focus_editor(window, cx);
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);
        self.context_menu = Some(OpenMenu {
            at,
            menu,
            _dismissed: dismissed,
        });
        cx.notify();
    }

    /// The open menu, over everything else, where it was opened.
    pub(super) fn context_menu_layer(&self) -> Option<impl IntoElement> {
        self.context_menu.as_ref().map(|open| {
            deferred(
                anchored()
                    .position(open.at)
                    .snap_to_window_with_margin(px(8.))
                    .child(div().occlude().child(open.menu.clone())),
            )
            .with_priority(2)
        })
    }
}
