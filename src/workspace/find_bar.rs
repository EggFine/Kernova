//! The find bar above the document: finds text, steps through the matches
//! and replaces them.

use super::{
    BrowseNext, BrowsePrevious, CloseFind, Find, FindNext, FindPrevious, Replace, Workspace,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_ui::{Button, Input};

/// The key context of the find bar, for closing it with Escape.
pub(super) const CONTEXT: &str = "FindBar";

/// Whether the find bar shows the replace field too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindMode {
    Find,
    Replace,
}

/// The find bar's fields. They keep their text while the bar is closed.
pub(super) struct FindBar {
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    case_sensitive: bool,
    /// `None` while the bar is closed.
    mode: Option<FindMode>,
    _subscriptions: Vec<Subscription>,
}

impl FindBar {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("查找"));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("替换为"));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, Workspace::on_query_event),
            cx.subscribe_in(&replacement, window, Workspace::on_replacement_event),
        ];
        FindBar {
            query,
            replacement,
            case_sensitive: false,
            mode: None,
            _subscriptions: subscriptions,
        }
    }
}

impl Workspace {
    pub(super) fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find_bar(FindMode::Find, window, cx);
    }

    pub(super) fn replace(&mut self, _: &Replace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find_bar(FindMode::Replace, window, cx);
    }

    /// Opens the bar with the text selected in the document, if it lies in
    /// one paragraph, and selects the query so typing replaces it.
    fn open_find_bar(&mut self, mode: FindMode, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let selection = editor.selection();
        let selected = (!selection.is_collapsed()
            && selection.anchor.block == selection.head.block)
            .then(|| {
                let paragraph = editor.document().paragraph(selection.head.block)?;
                let (from, to) = if selection.anchor.offset < selection.head.offset {
                    (selection.anchor.offset, selection.head.offset)
                } else {
                    (selection.head.offset, selection.anchor.offset)
                };
                Some(paragraph.text().get(from..to)?.to_owned())
            })
            .flatten()
            .filter(|text| !text.contains(['\n', '\t', '\u{c}']));
        self.find_bar.mode = Some(mode);
        self.find_bar.query.update(cx, |query, cx| {
            if let Some(text) = selected {
                query.set_value(text, window, cx);
            }
            query.select_all(window, cx);
            query.focus(window, cx);
        });
        self.search_document(cx);
        cx.notify();
    }

    pub(super) fn close_find(
        &mut self,
        _: &CloseFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.find_bar.mode.take().is_none() {
            cx.propagate();
            return;
        }
        self.editor
            .update(cx, |editor, cx| editor.set_search("", false, cx));
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub(super) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.step_match(true, window, cx);
    }

    pub(super) fn find_previous(
        &mut self,
        _: &FindPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_match(false, window, cx);
    }

    /// Ctrl+PageDown: the next match while a search is going, else the
    /// start of the next page, as Word browses.
    pub(super) fn browse_next(
        &mut self,
        _: &BrowseNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browse(true, window, cx);
    }

    /// Ctrl+PageUp: the previous match, or the start of the previous page.
    pub(super) fn browse_previous(
        &mut self,
        _: &BrowsePrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browse(false, window, cx);
    }

    /// A search is going while the bar is open with something to find.
    fn browse(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let searching =
            self.find_bar.mode.is_some() && !self.find_bar.query.read(cx).value().is_empty();
        if searching {
            self.step_match(forward, window, cx);
        } else {
            self.editor.update(cx, |editor, cx| {
                editor.go_to_page_start(forward, window, cx)
            });
        }
    }

    /// Selects the next or previous match, opening the bar if it is closed.
    fn step_match(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_bar.mode.is_none() {
            self.open_find_bar(FindMode::Find, window, cx);
        }
        self.editor.update(cx, |editor, cx| {
            if forward {
                editor.select_next_match(window, cx);
            } else {
                editor.select_previous_match(window, cx);
            }
        });
        cx.notify();
    }

    /// Searches the document for the query, as the bar now reads.
    fn search_document(&mut self, cx: &mut Context<Self>) {
        let query = self.find_bar.query.read(cx).value();
        let case_sensitive = self.find_bar.case_sensitive;
        self.editor.update(cx, |editor, cx| {
            editor.set_search(&query, case_sensitive, cx)
        });
    }

    fn on_query_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.search_document(cx);
                // As in most editors, typing moves to the first match after
                // the cursor.
                self.editor.update(cx, |editor, cx| {
                    let status = editor.search_status();
                    if status.is_some_and(|status| status.current.is_none() && status.count > 0) {
                        editor.select_next_match(window, cx);
                    }
                });
                cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => self.step_match(!shift, window, cx),
            _ => {}
        }
    }

    fn on_replacement_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::PressEnter { secondary, .. } = event {
            if *secondary {
                self.replace_all(window, cx);
            } else {
                self.replace_one(window, cx);
            }
        }
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let replacement = self.find_bar.replacement.read(cx).value();
        self.editor.update(cx, |editor, cx| {
            editor.replace_match(&replacement, window, cx);
        });
        cx.notify();
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let replacement = self.find_bar.replacement.read(cx).value();
        let count = self.editor.update(cx, |editor, cx| {
            editor.replace_all_matches(&replacement, window, cx)
        });
        if count > 0 {
            window.push_notification(Notification::info(format!("已替换 {count} 处。")), cx);
        }
        cx.notify();
    }

    fn toggle_case_sensitive(&mut self, cx: &mut Context<Self>) {
        self.find_bar.case_sensitive = !self.find_bar.case_sensitive;
        self.search_document(cx);
        cx.notify();
    }

    // ----- Rendering -------------------------------------------------------

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let mode = self.find_bar.mode?;
        let status = self.editor.read(cx).search_status();
        let count = status.map_or(0, |status| status.count);
        let shown = match status {
            None => String::new(),
            Some(status) if status.count == 0 => "无结果".into(),
            Some(status) => match status.current {
                Some(current) => format!("{}/{}", current + 1, status.count),
                None => format!("{} 个", status.count),
            },
        };
        let muted = cx.theme().muted_foreground;
        Some(
            h_flex()
                .key_context(CONTEXT)
                .flex_wrap()
                .px_2()
                .py_1()
                .gap_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .child(
                    div().flex_none().w(px(260.)).child(
                        Input::new(&self.find_bar.query)
                            .small()
                            .suffix(div().text_xs().text_color(muted).child(shown)),
                    ),
                )
                .child(
                    Button::new("previous-match")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronUp)
                        .accessibility_label("上一个")
                        .tooltip("上一个 (Shift+Enter)")
                        .disabled(count == 0)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.step_match(false, window, cx)),
                        ),
                )
                .child(
                    Button::new("next-match")
                        .ghost()
                        .small()
                        .icon(IconName::ChevronDown)
                        .accessibility_label("下一个")
                        .tooltip("下一个 (Enter)")
                        .disabled(count == 0)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.step_match(true, window, cx)),
                        ),
                )
                .child(
                    Button::new("case-sensitive")
                        .ghost()
                        .small()
                        .icon(IconName::CaseSensitive)
                        .accessibility_label("区分大小写")
                        .tooltip("区分大小写")
                        .selected(self.find_bar.case_sensitive)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_case_sensitive(cx))),
                )
                .when(mode == FindMode::Find, |row| {
                    row.child(
                        Button::new("show-replace")
                            .ghost()
                            .small()
                            .label("替换")
                            .tooltip("替换 (Ctrl+H)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_find_bar(FindMode::Replace, window, cx)
                            })),
                    )
                })
                .when(mode == FindMode::Replace, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .w(px(220.))
                            .child(Input::new(&self.find_bar.replacement).small()),
                    )
                    .child(
                        Button::new("replace-one")
                            .small()
                            .label("替换")
                            .tooltip("替换选中的这一处，再选中下一处 (Enter)")
                            .disabled(count == 0)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.replace_one(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("replace-all")
                            .small()
                            .label("全部替换")
                            .tooltip("全部替换 (Ctrl+Enter)")
                            .disabled(count == 0)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.replace_all(window, cx)),
                            ),
                    )
                })
                .child(div().flex_1())
                .child(
                    Button::new("close-find")
                        .ghost()
                        .small()
                        .icon(gpui_kit::component::IconName::Close)
                        .accessibility_label("关闭查找")
                        .tooltip("关闭 (Esc)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_find(&CloseFind, window, cx)
                        })),
                ),
        )
    }
}
