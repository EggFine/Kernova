//! How the calls of tools from outside are drawn: the card that asks, the
//! line that is left of it, and which tools the conversation has.

use super::Assistant;
use super::outside::{OutsideCall, State};
use crate::assistant::outside::{Shown, grouped};
use crate::assistant::prefs;
use crate::settings::{SettingsPage, open_settings};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_look::{BODY, CAPTION, TypeScale as _, card, radius_lg};
use neo_ui::chat::{ApprovalCard, ApprovalChoice, ToolCall, ToolCallStatus};
use neo_ui::{Button, DropdownMenu as _, MenuItem, inset};
use std::rc::Rc;

/// How tall what is sent may be before it scrolls: who gets it and the
/// buttons are to be in sight together.
const TALLEST: Rems = Rems(7.5);

/// The most shown of an answer, in characters: it is there to be glanced at,
/// and all of it went to the model.
const MOST_OF_ANSWER: usize = 4000;

/// More characters than this are said to be so many.
const COUNTED_FROM: usize = 200;

impl Assistant {
    pub(super) fn outside_part(&self, call: &OutsideCall, cx: &mut Context<Self>) -> AnyElement {
        let id = call.id;
        let (server, tool) = (&call.offered.server_name, &call.offered.tool.name);
        let line = |title: String, status: ToolCallStatus| {
            ToolCall::new(("assistant-outside", id), title)
                .icon(IconName::Plug)
                .status(status)
        };
        // The line opens on a box of its own.
        let sent = |cx: &App| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_0p5()
                .child(said(sent_to(call), cx))
                .child(parts(
                    &call.sent,
                    plain_box(("assistant-sent", id).into()),
                    cx,
                ))
        };
        match &call.state {
            State::Asking { is_armed, .. } => self.asking(call, *is_armed, cx),
            State::Connecting => {
                line(format!("正在连接“{server}”"), ToolCallStatus::Running).into_any_element()
            }
            State::Sent => line(
                format!("正在等“{server}”的 {tool}"),
                ToolCallStatus::Running,
            )
            .child(sent(cx))
            .into_any_element(),
            State::Answered { text, is_error } => {
                let status = match is_error {
                    true => ToolCallStatus::failed("它说没有做成。"),
                    false => ToolCallStatus::Done,
                };
                line(format!("问了“{server}”：{tool}"), status)
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .child(sent(cx))
                            .child(answer_box(id, text, cx)),
                    )
                    .into_any_element()
            }
            State::Failed(why) => {
                let status = ToolCallStatus::failed(why.clone());
                line(format!("没用成“{server}”的 {tool}"), status).into_any_element()
            }
            State::Denied => quiet(
                IconName::Ban,
                format!("你没有让它用“{server}”的 {tool}，什么都没发出去。"),
                cx,
            ),
            State::Stopped { was_sent: false } => quiet(
                IconName::Ban,
                format!("没有用“{server}”的 {tool}，什么都没发出去。"),
                cx,
            ),
            State::Stopped { was_sent: true } => quiet(
                IconName::Plug,
                format!("停在“{server}”的 {tool}：已经发过去了，它可能已经做了。"),
                cx,
            ),
        }
    }

    /// The card that asks.
    fn asking(&self, call: &OutsideCall, is_armed: bool, cx: &mut Context<Self>) -> AnyElement {
        let id = call.id;
        let cautions = call.cautions.iter().map(|caution| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_1p5()
                .text_size(CAPTION)
                .line_height(relative(1.5))
                .child(
                    div().flex_none().pt(rems(0.125)).child(
                        Icon::new(IconName::TriangleAlert)
                            .size(rems(0.875))
                            .text_color(cx.theme().warning),
                    ),
                )
                .child(div().flex_1().min_w_0().child(caution.clone()))
        });
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(parts(
                &call.sent,
                words_box(("assistant-ask-sent", id).into(), cx),
                cx,
            ))
            .children(cautions);
        // The focus stays where it is: a key meant for the message or the
        // file is no answer.
        let decide = cx.listener(move |this, choice: &ApprovalChoice, window, cx| {
            this.choose(id, *choice, window, cx);
        });
        let card = match call.offered.tool.destroys {
            true => every_time_card(call, body, decide, cx),
            false => ApprovalCard::new(("assistant-ask", id), call.offered.question())
                .description(sent_to(call))
                .child(body)
                .on_decide(decide)
                .into_any_element(),
        };
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(card)
            // Nor is a press meant for what was here just before.
            .when(!is_armed, |it| {
                it.child(div().absolute().inset_0().occlude())
            })
            .into_any_element()
    }

    /// Which servers' tools the conversation has, once there are any.
    pub(super) fn outside_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let prefs = prefs::current(cx);
        let asked = super::asked(prefs.service(), cx);
        let servers: Vec<(String, String, String, bool, bool)> = prefs
            .outside()
            .iter()
            .filter(|server| server.usable().next().is_some())
            .map(|server| {
                // A conversation keeps the tools it began with.
                let can = self.conversation.is_none() || self.outside.has(&server.id);
                let is_in = can && !self.outside.is_left_out(&server.id);
                let (id, name) = (server.id.clone(), server.name.clone());
                (id, name, server.place.who(), can, is_in)
            })
            .collect();
        if servers.is_empty() || !asked.is_some_and(|asked| asked.tools) {
            return None;
        }
        let count = servers.iter().filter(|server| server.4).count();
        let this = cx.entity().downgrade();
        let button = Button::new("assistant-outside")
            .ghost()
            .small()
            .icon(IconName::Plug)
            .label(count.to_string())
            .caret()
            .accessibility_label(format!("外接工具：{count} 个"))
            .tooltip("这个对话能用的外接工具")
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.label("这个对话能用的外接工具").max_w(rems(20.));
                let menu = servers.iter().fold(menu, |menu, server| {
                    let (id, name, who, can, is_in) = server.clone();
                    let this = this.clone();
                    let note = match can {
                        true => who,
                        false => "从下一个对话开始能用".to_owned(),
                    };
                    menu.item(
                        MenuItem::new(name)
                            .description(note)
                            .checked(is_in)
                            .disabled(!can)
                            .on_click(move |_, window, cx| {
                                let _ = this.update(cx, |this, cx| {
                                    this.outside.leave_out(&id, is_in);
                                    this.enter(window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                });
                menu.separator()
                    .item(MenuItem::new("管理外接工具…").on_click(|_, _, cx| {
                        open_settings(Some(SettingsPage::Outside), cx);
                    }))
            })
            .anchor(Anchor::BottomLeft);
        Some(button)
    }
}

/// The card for a tool that says it deletes or changes things, which is
/// asked about every time: neo-ui's own always offers to allow it for the
/// conversation too. To go once that can be left out there.
fn every_time_card(
    call: &OutsideCall,
    body: Div,
    decide: impl Fn(&ApprovalChoice, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let id: ElementId = ("assistant-ask", call.id).into();
    let theme = cx.theme();
    let question = SharedString::from(call.offered.question());
    let decide = Rc::new(decide);
    let button = |name: &'static str, label: &'static str, choice: ApprovalChoice| {
        let decide = decide.clone();
        Button::new((id.clone(), name))
            .small()
            .label(label)
            .on_click(move |_, window, cx| decide(&choice, window, cx))
    };
    let asking = LiveRegion::new((id.clone(), "said"), format!("需要你允许：{question}"))
        .assertive()
        .absolute()
        .size_0()
        .overflow_hidden();
    v_flex()
        .id(id.clone())
        .test_support()
        .role(Role::Group)
        .aria_label(question.clone())
        .relative()
        .w_full()
        .min_w_0()
        .gap_2p5()
        .p_3()
        .rounded(radius_lg(cx))
        .border_1()
        .border_color(theme.border)
        .bg(card(cx))
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .h(rems(1.375))
                        .flex()
                        .items_center()
                        .child(
                            Icon::new(IconName::ShieldAlert)
                                .size(rems(1.))
                                .text_color(theme.danger),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .text_size(BODY)
                                .line_height(rems(1.375))
                                .font_weight(FontWeight::MEDIUM)
                                .child(question),
                        )
                        .child(said(sent_to(call), cx))
                        .child(body),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .child(button("once", "允许一次", ApprovalChoice::Once).primary())
                .child(button("deny", "不允许", ApprovalChoice::Deny).outline()),
        )
        .child(asking)
        .into_any_element()
}

/// A line in quiet words.
fn quiet(icon: IconName, said: String, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap_1()
        .text_size(CAPTION)
        .line_height(relative(1.5))
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .flex_none()
                .pt(rems(0.125))
                .child(Icon::new(icon).size(rems(0.875))),
        )
        .child(div().flex_1().min_w_0().child(said))
        .into_any_element()
}

/// Small words over a box.
fn said(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_caption()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Who gets what a call sends, and how much it is, as the box may hide some.
fn sent_to(call: &OutsideCall) -> String {
    let to = call.offered.sent_to();
    match call.sent.count {
        count if count > COUNTED_FROM => format!("{to}，共 {} 个字", grouped(count)),
        _ => to,
    }
}

/// All that a call sends, in a box that scrolls once it is long.
fn parts(sent: &Shown, words: Stateful<Div>, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    if sent.parts.is_empty() {
        return said("不带任何内容。", cx).into_any_element();
    }
    let parts = sent.parts.iter().map(|(name, value)| {
        let is_long = value.contains('\n') || value.chars().count() > 24;
        let name = div()
            .flex_none()
            .text_color(muted)
            .child(format!("{name}："));
        let value = div().min_w_0().child(value.clone());
        match is_long {
            true => v_flex().w_full().min_w_0().child(name).child(value),
            false => h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .child(name)
                .child(value.flex_1()),
        }
    });
    words.children(parts).into_any_element()
}

/// What came back.
fn answer_box(id: u64, text: &SharedString, cx: &App) -> AnyElement {
    if text.is_empty() {
        return said("它没有回文字。", cx).into_any_element();
    }
    let count = text.chars().count();
    let shown: String = text.chars().take(MOST_OF_ANSWER).collect();
    let title = match count > MOST_OF_ANSWER {
        true => format!(
            "它回了 {} 个字，这里是前 {} 个",
            grouped(count),
            grouped(MOST_OF_ANSWER)
        ),
        false => "它回的内容".to_owned(),
    };
    v_flex()
        .w_full()
        .min_w_0()
        .gap_0p5()
        .child(said(title, cx))
        .child(plain_box(("assistant-answered", id).into()).child(shown))
        .into_any_element()
}

/// The box on the card.
fn words_box(id: ElementId, cx: &App) -> Stateful<Div> {
    scrolls(inset(cx).px_2().py_1p5(), id)
        .gap_1()
        .text_color(cx.theme().foreground)
}

/// What is inside a box already.
fn plain_box(id: ElementId) -> Stateful<Div> {
    scrolls(div(), id)
}

fn scrolls(words: Div, id: ElementId) -> Stateful<Div> {
    words
        .id(id)
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .max_h(TALLEST)
        .overflow_y_scroll()
        .text_size(CAPTION)
        .line_height(relative(1.5))
}
