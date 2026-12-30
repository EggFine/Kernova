//! The find bar above the document: finds text, steps through the matches
//! and replaces them.

use super::{
    BrowseNext, BrowsePrevious, CloseFind, Find, FindNext, FindPrevious, Replace, Workspace,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_ui::{Button, Input, Toast};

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
        if self.find_bar.mode.is_none() {
            self.navigation = Some(0);
        }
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
        self.navigation = None;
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
        if let Some(page) = &mut self.navigation {
            *page = 0;
        }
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
                // With navigation dismissed, update the count without
                // scrolling away from the reader's current position.
                self.editor.update(cx, |editor, cx| {
                    let status = editor.search_status();
                    if self.navigation.is_some()
                        && status.is_some_and(|status| status.current.is_none() && status.count > 0)
                    {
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
            window.push_notification(Toast::info(format!("已替换 {count} 处。")), cx);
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

impl Workspace {
    pub(super) fn navigation_pane(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        use crate::side_pane::{PaneHeader, SidePane};
        use kernova_document::{Position, Range};
        let start = self.navigation?;
        let ed = self.editor.read(cx);
        let doc = ed.document();
        let results = ed.search_results();
        let searching = ed.search_status().is_some();
        let mut entries = Vec::new();
        const LIMIT: usize = 60;
        let total = if searching {
            for (i, r) in results.iter().enumerate().skip(start).take(LIMIT) {
                if let Some(p) = doc.paragraph(r.start.block) {
                    let text = p.text();
                    let before = text.get(..r.start.offset).unwrap_or_default();
                    let from = before.char_indices().rev().nth(8).map_or(0, |(x, _)| x);
                    let snippet = text[from..].chars().take(38).collect::<String>();
                    entries.push((format!("{}  {snippet}", i + 1), *r));
                }
            }
            results.len()
        } else {
            let mut count = 0;
            for (id, p) in doc.paragraphs() {
                if let Some(level) = doc
                    .styles()
                    .get(&p.style)
                    .and_then(|style| style.outline_level)
                {
                    if count >= start && entries.len() < LIMIT {
                        let at = Position::new(id, 0);
                        entries.push((
                            format!("{}{}", "　".repeat(level.min(8) as usize), p.text()),
                            Range::new(at, at),
                        ));
                    }
                    count += 1;
                }
            }
            count
        };
        let title = if searching {
            "查找结果"
        } else {
            "文档大纲"
        };
        let weak = cx.weak_entity();
        let header = PaneHeader::new("navigation-header", format!("{title}  {total}")).on_close(
            "关闭导航",
            "关闭导航",
            move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.navigation = None;
                    cx.notify()
                });
            },
        );
        let mut list = gpui_kit::component::v_flex()
            .id("navigation-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2();
        if total == 0 {
            list = list.child(
                div()
                    .p_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(if searching {
                        "没有匹配项"
                    } else {
                        "应用标题样式后，此处会显示文档大纲。"
                    }),
            );
        }
        for (i, (text, range)) in entries.into_iter().enumerate() {
            list = list.child(
                Button::new(("navigate", start + i))
                    .ghost()
                    .w_full()
                    .justify_start()
                    .accessibility_label(text.clone())
                    .child(div().min_w_0().truncate().child(text))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.editor
                            .update(cx, |ed, cx| ed.visit_range(range, w, cx));
                        this.focus_editor(w, cx);
                    })),
            );
        }
        let controls = h_flex()
            .justify_between()
            .p_1()
            .child(
                Button::new("nav-back")
                    .ghost()
                    .small()
                    .label("上一组")
                    .disabled(start == 0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigation = Some(start.saturating_sub(LIMIT));
                        cx.notify();
                    })),
            )
            .child(
                Button::new("nav-next")
                    .ghost()
                    .small()
                    .label("下一组")
                    .disabled(start + LIMIT >= total)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigation = Some(start + LIMIT);
                        cx.notify();
                    })),
            );
        Some(
            SidePane::new("document-navigation", header)
                .width(px(232.))
                .child(list)
                .children((total > LIMIT || start > 0).then(|| controls.into_any_element())),
        )
    }
}
