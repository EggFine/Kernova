//! The 插入链接 dialog (Ctrl+K): the text a link shows and its address. On
//! a link, it edits that link and can take it away.

use super::{InsertLink, Workspace};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::Editor;
use kernova_editor::links::normalize_address;
use neo_ui::{Button, Input, field, fields};

/// The dialog's state while it is open.
struct LinkForm {
    /// The text the link shows, unless the selection spans paragraphs or
    /// holds pictures, which are linked as they are.
    text: Option<Entity<InputState>>,
    address: Entity<InputState>,
    error: Option<SharedString>,
}

impl LinkForm {
    /// The text and address to link with, or `None` after showing why not.
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<(Option<String>, String)> {
        let address = normalize_address(&self.address.read(cx).value());
        if address.is_empty() {
            self.error = Some("请填写链接的地址，例如 https://example.com。".into());
            cx.notify();
            return None;
        }
        self.error = None;
        let text = self
            .text
            .as_ref()
            .map(|text| text.read(cx).value().trim().to_owned());
        Some((text, address))
    }
}

impl Render for LinkForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .when_some(self.text.clone(), |form, text| {
                form.child(field().label("要显示的文字").child(Input::new(&text)))
            })
            .child(field().label("地址").child(Input::new(&self.address)))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

/// Links the selection as the form says, if it is valid. Returns whether
/// the dialog may close.
fn apply(
    form: &Entity<LinkForm>,
    editor: &WeakEntity<Editor>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some((text, address)) = form.update(cx, |form, cx| form.validated(cx)) else {
        return false;
    };
    let _ = editor.update(cx, |editor, cx| {
        editor.set_link(text, Some(address), window, cx)
    });
    true
}

impl Workspace {
    pub(super) fn insert_link(
        &mut self,
        _: &InsertLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = self
            .editor
            .update(cx, |editor, cx| editor.link_draft(window, cx));
        let editing = draft.address.is_some();
        let form = cx.new(|cx| {
            let text = draft
                .text
                .map(|text| cx.new(|cx| InputState::new(window, cx).default_value(text)));
            let address = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("https://")
                    .default_value(draft.address.unwrap_or_default())
            });
            LinkForm {
                text,
                address,
                error: None,
            }
        });
        // The address is what is typed first, as in Word.
        let address = form.read(cx).address.clone();
        window.defer(cx, move |window, cx| {
            address.update(cx, |input, cx| input.focus(window, cx));
        });
        let editor = self.editor.downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let ok = {
                let form = form.clone();
                let editor = editor.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(&form, &editor, window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            let remove = {
                let editor = editor.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = editor.update(cx, |editor, cx| editor.set_link(None, None, window, cx));
                    window.close_dialog(cx);
                }
            };
            dialog
                .title(if editing {
                    "编辑链接"
                } else {
                    "插入链接"
                })
                .w(px(480.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let editor = editor.clone();
                    move |_, window, cx| apply(&form, &editor, window, cx)
                })
                .footer(
                    DialogFooter::new()
                        .when(editing, |footer| {
                            footer.child(
                                Button::new("remove-link")
                                    .danger()
                                    .label("删除链接")
                                    .on_click(remove),
                            )
                        })
                        .child(
                            Button::new("cancel-link")
                                .outline()
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("apply-link")
                                .primary()
                                .label("确定")
                                .on_click(ok),
                        ),
                )
        });
    }
}
