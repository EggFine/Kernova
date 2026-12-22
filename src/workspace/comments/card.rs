//! What a card says and how it looks.

use super::{BUBBLE, CommentCards, Which, Writing};
use crate::author::{self, Written};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Document, IMAGE_CHAR, StoryId};
use neo_ui::{Button, DropdownMenu as _, MenuItem, Textarea, more_button, tooltip};
use std::ops::Range;

/// How many lines of a comment show while its card is not at work in, and
/// how many replies.
const LINES: usize = 4;
const REPLIES: usize = 2;

/// What a card shows.
#[derive(Clone, PartialEq)]
pub(super) struct Card {
    pub which: Which,
    pub color: Hsla,
    /// The first comment and those of its replies that show.
    entries: Vec<Entry>,
    /// How many replies there are, shown or not.
    replies: usize,
    done: bool,
    is_active: bool,
    is_hovered: bool,
    /// Whether it can be written on.
    pub is_open: bool,
    /// Whether a reply was begun and not posted.
    has_unposted: bool,
    rem: Pixels,
}

/// One comment on a card.
#[derive(Clone, PartialEq)]
pub(super) struct Entry {
    id: StoryId,
    name: SharedString,
    initials: SharedString,
    color: Hsla,
    written: Option<Written>,
    text: SharedString,
    looks: Vec<(Range<usize>, HighlightStyle)>,
    is_mine: bool,
}

/// The text of a comment, with how its parts look.
fn rich_text(
    doc: &Document,
    id: StoryId,
    link: Hsla,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut text = String::new();
    let mut looks = Vec::new();
    let paragraphs = doc.story(id).unwrap_or_default().iter();
    for (at, paragraph) in paragraphs
        .filter_map(|block| block.as_paragraph())
        .enumerate()
    {
        if at > 0 {
            text.push('\n');
        }
        for run in &paragraph.runs {
            let start = text.len();
            match run.props.image {
                Some(_) => text.push_str(&run.text.replace(IMAGE_CHAR, "[图片]")),
                None => text.push_str(&run.text.replace(IMAGE_CHAR, "")),
            }
            let props = doc.effective_run_props(paragraph, &run.props);
            let line = |shown: bool| {
                shown.then(|| UnderlineStyle {
                    thickness: px(1.),
                    ..UnderlineStyle::default()
                })
            };
            let look = HighlightStyle {
                font_weight: (props.bold == Some(true)).then_some(FontWeight::BOLD),
                font_style: (props.italic == Some(true)).then_some(FontStyle::Italic),
                underline: line(props.underline == Some(true) || props.link.is_some()),
                strikethrough: (props.strikethrough == Some(true)).then(|| StrikethroughStyle {
                    thickness: px(1.),
                    ..StrikethroughStyle::default()
                }),
                color: props.link.is_some().then_some(link),
                ..HighlightStyle::default()
            };
            if look != HighlightStyle::default() && text.len() > start {
                looks.push((start..text.len(), look));
            }
        }
    }
    (text, looks)
}

impl CommentCards {
    /// What the card of a thread, or of the comment being written, says
    /// now. `over` is the card open over the page.
    pub(super) fn card(
        &self,
        which: Which,
        over: Option<Which>,
        window: &Window,
        cx: &App,
    ) -> Card {
        let editor = self.editor.read(cx);
        let doc = editor.document();
        let me = author::me(cx);
        let now = author::now();
        let link = cx.theme().link;
        let is_active = which.is_none() || editor.active_comment() == which;
        let is_rewritten = self.rewriting.as_ref().is_some_and(|(id, _)| {
            let comment = doc.comment(*id);
            comment.is_some_and(|comment| Some(comment.reply_to.unwrap_or(*id)) == which)
        });
        let is_open = is_active || is_rewritten || over == Some(which);
        let mut card = Card {
            which,
            color: editor.color_of(&me),
            entries: Vec::new(),
            replies: 0,
            done: false,
            is_active,
            is_hovered: self.hovered == Some(which),
            is_open,
            has_unposted: false,
            rem: window.rem_size(),
        };
        let threads = editor.comment_threads();
        let Some(thread) = which.and_then(|id| threads.iter().find(|thread| thread.id == id))
        else {
            return card;
        };
        let entry = |id: StoryId| -> Option<Entry> {
            let comment = doc.comment(id)?;
            let by = &comment.by.author;
            let (text, looks) = rich_text(doc, id, link);
            let initials = match comment.initials.trim() {
                "" => by.initials(),
                own => own.chars().take(2).collect(),
            };
            Some(Entry {
                id,
                name: match by.name().trim() {
                    "" => "未署名".into(),
                    name => name.to_owned().into(),
                },
                initials: initials.into(),
                color: editor.color_of(by),
                written: comment.by.at.map(|at| author::written(at, now)),
                text: text.into(),
                looks,
                is_mine: *by == me,
            })
        };
        let first = entry(thread.id);
        card.color = first.as_ref().map_or(card.color, |first| first.color);
        card.done = doc.comment(thread.id).is_some_and(|comment| comment.done);
        card.replies = thread.replies.len();
        let hidden = match is_open {
            true => 0,
            false => thread.replies.len().saturating_sub(REPLIES),
        };
        let shown = thread.replies[hidden..].iter().copied();
        card.entries = first.into_iter().chain(shown.filter_map(entry)).collect();
        let reply = self.replies.get(&thread.id);
        card.has_unposted = reply.is_some_and(|reply| !super::said(&reply.text, cx).is_empty());
        card
    }

    pub(super) fn draw(
        &mut self,
        card: &Card,
        width: Pixels,
        most: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(id) = card.which else {
            return self.draw_draft(card, width, cx);
        };
        let focus = self.card_focus(id, window, cx);
        if card.is_open && !card.done && !self.replies.contains_key(&id) {
            let reply = self.writing("", "回复…", window, cx, Self::post_reply);
            self.replies.insert(id, reply);
        }
        let body = match card.done && !card.is_open {
            true => self.draw_resolved(card, cx),
            false => self.draw_thread(card, cx),
        };
        surface(element_id("comment", id), card, width, cx)
            .track_focus(&focus)
            .focus_visible(|style| style.border_color(cx.theme().ring))
            .role(Role::Comment)
            .aria_label(card.said())
            .when_some(most, |surface, most| {
                surface.max_h(most).overflow_y_scroll()
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.editor
                        .update(cx, |editor, cx| editor.set_active_comment(Some(id), cx));
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                this.on_card_key(id, event, window, cx)
            }))
            .child(body)
            .test_support()
            .into_any_element()
    }

    fn post_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thread) = self.active(cx) {
            self.reply(thread, window, cx);
        }
    }

    /// A new comment's card.
    fn draw_draft(&self, card: &Card, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let me = author::me(cx);
        let writer = Entry {
            id: StoryId::BODY,
            name: me.name().to_owned().into(),
            initials: author::new_comment(cx).initials.into(),
            color: card.color,
            written: None,
            text: SharedString::default(),
            looks: Vec::new(),
            is_mine: true,
        };
        surface("new-comment", card, width, cx)
            .role(Role::Form)
            .aria_label("新批注")
            .child(header(&writer, cx))
            .children(self.draft.as_ref().map(|draft| {
                let can_post = !super::said(&draft.text, cx).is_empty();
                self.writing_box(
                    draft,
                    Buttons {
                        said: "批注",
                        keep: "发布",
                        can_keep: can_post,
                        always: true,
                    },
                    Self::post,
                    Self::discard,
                    cx,
                )
            }))
            .test_support()
            .into_any_element()
    }

    /// A resolved thread that is not at work in: one quiet line.
    fn draw_resolved(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let first = card.entries.first();
        h_flex()
            .gap_1p5()
            .min_w_0()
            .text_xs()
            .text_color(muted)
            .child(Icon::new(IconName::Check).size_3p5().flex_none())
            .child(div().flex_none().child("已解决"))
            .children(first.map(|first| {
                div().min_w_0().truncate().child(format!(
                    "{}：{}",
                    first.name,
                    first.text.replace('\n', " ")
                ))
            }))
            .into_any_element()
    }

    fn draw_thread(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let shown = card.entries.len().saturating_sub(1);
        let hidden = card.replies - shown.min(card.replies);
        let mut entries = card.entries.iter();
        let first = entries.next().map(|first| self.draw_entry(first, card, cx));
        let replies: Vec<AnyElement> = entries
            .map(|reply| self.draw_entry(reply, card, cx))
            .collect();
        let id = card.which.unwrap_or(StoryId::BODY);
        v_flex()
            .gap_3()
            .children(first)
            .when(hidden > 0, |thread| {
                let more = div().text_xs().text_color(muted);
                thread.child(more.child(format!("还有 {hidden} 条回复")))
            })
            .children(replies)
            .when(card.done, |thread| {
                thread.child(
                    h_flex()
                        .justify_between()
                        .text_xs()
                        .text_color(muted)
                        .child(
                            h_flex()
                                .gap_1p5()
                                .child(Icon::new(IconName::Check).size_3p5())
                                .child("已解决"),
                        )
                        .child(
                            Button::new("reopen")
                                .outline()
                                .xsmall()
                                .icon(IconName::RotateCcw)
                                .label("重新打开")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.resolve(id, false, window, cx)
                                })),
                        ),
                )
            })
            .map(|thread| match self.replies.get(&id) {
                Some(reply) if card.is_open && !card.done => {
                    let can_post = !super::said(&reply.text, cx).is_empty();
                    thread.child(self.writing_box(
                        reply,
                        Buttons {
                            said: "回复",
                            keep: "回复",
                            can_keep: can_post,
                            always: false,
                        },
                        Self::post_reply,
                        move |this, window, cx| {
                            this.replies.remove(&id);
                            this.go_to_card(id, window, cx);
                        },
                        cx,
                    ))
                }
                _ if card.has_unposted => thread.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("有一条回复还没发出"),
                ),
                _ => thread,
            })
            .into_any_element()
    }

    /// One comment: who, when and what, and what can be done with it.
    fn draw_entry(&self, entry: &Entry, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let id = entry.id;
        let is_first = card.which == Some(id);
        let rewriting = self.rewriting.as_ref().filter(|(at, _)| *at == id);
        let shows_commands = (card.is_open || card.is_hovered) && rewriting.is_none();
        let commands = h_flex()
            .flex_none()
            .when(is_first && !card.done, |commands| {
                commands.child(
                    Button::new(element_id("resolve", id))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Check)
                        .accessibility_label("解决")
                        .tooltip("解决这条批注")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.resolve(id, true, window, cx)
                        })),
                )
            })
            .child(self.menu(entry, is_first, cx));
        let text = StyledText::new(entry.text.clone()).with_highlights(entry.looks.clone());
        v_flex()
            .gap_1p5()
            .min_w_0()
            .child(header(entry, cx).when(shows_commands, |header| header.child(commands)))
            .child(match rewriting {
                Some((_, writing)) => self
                    .writing_box(
                        writing,
                        Buttons {
                            said: "批注",
                            keep: "保存",
                            can_keep: !super::said(&writing.text, cx).is_empty(),
                            always: true,
                        },
                        Self::keep_rewritten,
                        Self::stop_rewriting,
                        cx,
                    )
                    .into_any_element(),
                None => div()
                    .text_sm()
                    .whitespace_normal()
                    .when(card.done, |text| {
                        text.text_color(cx.theme().muted_foreground)
                    })
                    .when(!card.is_open, |text| text.line_clamp(LINES).text_ellipsis())
                    .child(text)
                    .into_any_element(),
            })
            .into_any_element()
    }

    fn menu(&self, entry: &Entry, is_first: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let id = entry.id;
        let is_mine = entry.is_mine;
        let text = entry.text.clone();
        let cards = cx.weak_entity();
        let removed = if is_first {
            "删除批注"
        } else {
            "删除回复"
        };
        more_button(element_id("comment-more", id))
            .xsmall()
            .tooltip("更多")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let on_cards = |f: fn(&mut Self, StoryId, &mut Window, &mut Context<Self>)| {
                    let cards = cards.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ = cards.update(cx, |cards, cx| f(cards, id, window, cx));
                    }
                };
                let text = text.clone();
                menu.when(is_mine, |menu| {
                    menu.item(MenuItem::new("编辑").on_click(on_cards(Self::rewrite)))
                })
                .item(MenuItem::new("复制文字").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()))
                }))
                .separator()
                .item(
                    MenuItem::new(removed)
                        .danger()
                        .on_click(on_cards(Self::remove)),
                )
            })
    }

    /// A text being written, with what ends it under it.
    fn writing_box(
        &self,
        writing: &Writing,
        buttons: Buttons,
        keep: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        stop: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        v_flex()
            .gap_2()
            .child(
                Textarea::new(&writing.text)
                    .accessibility_label(buttons.said)
                    .min_h(rems(2.))
                    .py_1p5()
                    .text_sm(),
            )
            .when(buttons.always || buttons.can_keep, |area| {
                area.child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("stop-writing")
                                .ghost()
                                .xsmall()
                                .label("取消")
                                .on_click(
                                    cx.listener(move |this, _, window, cx| stop(this, window, cx)),
                                ),
                        )
                        .child(
                            Button::new("keep-writing")
                                .primary()
                                .xsmall()
                                .label(buttons.keep)
                                .tooltip(format!("{} (Ctrl+Enter)", buttons.keep))
                                .disabled(!buttons.can_keep)
                                .on_click(
                                    cx.listener(move |this, _, window, cx| keep(this, window, cx)),
                                ),
                        ),
                )
            })
    }

    /// The bubble at the page's edge that opens a card over the page.
    pub(super) fn bubble(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let which = card.which;
        let is_open = self.open == Some(which);
        let theme = cx.theme();
        let (paper, count) = (white(), card.replies + 1);
        let quiet = card.done && !is_open;
        let color = if quiet {
            theme.muted_foreground
        } else {
            card.color
        };
        let id: ElementId = match which {
            Some(id) => element_id("comment-bubble", id),
            None => "new-comment-bubble".into(),
        };
        let filled = card.is_active || is_open;
        div()
            .id(id)
            .size(BUBBLE)
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(color)
            .bg(if filled { color } else { paper })
            .text_color(if filled { paper } else { color })
            .shadow_sm()
            .cursor_pointer()
            .block_mouse_except_scroll()
            .role(Role::Button)
            .aria_label(card.said())
            .tooltip(tooltip(match (card.entries.first(), count) {
                (Some(first), 1) => format!("{}的批注", first.name),
                (Some(first), _) => format!("{}的批注，{} 条回复", first.name, card.replies),
                (None, _) => "新批注".to_owned(),
            }))
            .on_click(cx.listener(move |this, _, window, cx| match which {
                _ if this.open == Some(which) => this.leave(window, cx),
                Some(id) => this.go_to_card(id, window, cx),
                None => this.begin(window, cx),
            }))
            .child(match (card.done, count) {
                (true, _) => Icon::new(IconName::Check).size_3p5().into_any_element(),
                (false, 1) => Icon::new(IconName::MessageSquareText)
                    .size_3p5()
                    .into_any_element(),
                (false, count) => div().text_xs().child(count.to_string()).into_any_element(),
            })
            .test_support()
            .into_any_element()
    }
}

impl Card {
    /// What a screen reader says of it.
    fn said(&self) -> String {
        let Some(first) = self.entries.first() else {
            return "新批注".to_owned();
        };
        let mut said = format!("{}的批注", first.name);
        if let Some(written) = &first.written {
            said += &format!("，{}", written.short);
        }
        if self.done {
            said += "，已解决";
        }
        said += &format!("：{}", first.text);
        if self.replies > 0 {
            said += &format!("。{} 条回复", self.replies);
        }
        said
    }
}

/// What the buttons under a text being written say.
struct Buttons {
    /// The name of the text for a screen reader.
    said: &'static str,
    keep: &'static str,
    can_keep: bool,
    /// Whether they show before anything is written.
    always: bool,
}

/// The name of an element that is there once for each comment.
fn element_id(name: &str, id: StoryId) -> ElementId {
    ElementId::Name(format!("{name}-{id}").into())
}

/// The surface of a card: raised while it is at work in.
fn surface(
    id: impl Into<ElementId>,
    card: &Card,
    width: Pixels,
    cx: &mut Context<CommentCards>,
) -> Stateful<Div> {
    let which = card.which;
    let theme = cx.theme();
    let is_quiet = card.done && !card.is_open;
    v_flex()
        .id(id)
        .w(width)
        .gap_2()
        .px_3()
        .map(|surface| match is_quiet {
            true => surface.py_1p5(),
            false => surface.py_2p5(),
        })
        .rounded(neo_look::radius_lg(cx))
        .border_1()
        .border_color(match card.is_open {
            true => card.color.opacity(0.6),
            false => theme.border,
        })
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .when(card.is_open, |surface| surface.shadow_md())
        .block_mouse_except_scroll()
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| this.hover(which, *hovered, cx)))
}

/// Who wrote a comment and when.
fn header(entry: &Entry, cx: &App) -> Div {
    let theme = cx.theme();
    let rim = match theme.is_dark() {
        true => white().opacity(0.3),
        false => transparent_black(),
    };
    h_flex()
        .h_6()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .size_6()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(entry.color)
                .border_1()
                .border_color(rim)
                .text_color(white())
                .text_size(rems(0.625))
                .font_weight(FontWeight::SEMIBOLD)
                .child(entry.initials.clone()),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_baseline()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(entry.name.clone()),
                )
                .children(entry.written.as_ref().map(|written| {
                    div()
                        .id(element_id("comment-time", entry.id))
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(written.short.clone())
                        .tooltip(tooltip(written.full.clone()))
                })),
        )
}
