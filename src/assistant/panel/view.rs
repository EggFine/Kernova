//! How the sidebar is drawn: its title and model at the top, the
//! conversation, and the message box with what goes along under it.

use super::{Answer, Assistant, Doing, End, Entry, Part};
use crate::assistant::surface::{Bring, Step, StepKind};
use crate::assistant::{ServiceForm, keys, prefs};
use crate::settings::{SettingsPage, open_settings};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_ai::{ErrorKind, Service};
use kernova_document::RequestState;
use neo_look::{CAPTION, TypeScale as _};
use neo_ui::chat::{ChatList, ChatMessage, ChatRole, PromptInput};
use neo_ui::{Button, Confirm, DropdownMenu as _, Markdown, MenuItem, Spinner};

/// How many reads in a row, and how many changes, are shown one by one
/// before they fold into one line. What it changed matters more.
const MOST_READS: usize = 2;
const MOST_EDITS: usize = 8;

/// How far a small button's icon is from its edge, for words to line up
/// with it.
const BUTTON_INSET: Rems = Rems(0.875);

impl Render for Assistant {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.is_ready(cx);
        if ready {
            // Nothing typed into it stays behind.
            self.form = None;
        }
        let body = if ready {
            v_flex()
                .flex_1()
                .min_h_0()
                .child(self.conversation(cx))
                .child(self.message_box(cx))
                .into_any_element()
        } else {
            self.setting_up(window, cx)
        };
        v_flex()
            .id("assistant")
            .key_context("Assistant")
            .role(Role::Region)
            .aria_label("AI 助手")
            .track_focus(&self.focus)
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // Its own menu is the message box's; the document's stays shut.
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(self.header(ready, cx))
            .child(body)
            .test_support()
    }
}

impl Assistant {
    fn header(&self, ready: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.entries.is_empty();
        h_flex()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .pl_3()
            .pr_1p5()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_shrink_0()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AI 助手"),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .when(ready, |row| row.child(self.model_button(cx))),
            )
            .when(ready, |row| {
                row.child(
                    Button::new("assistant-new")
                        .ghost()
                        .small()
                        .icon(IconName::SquarePen)
                        .accessibility_label("新对话")
                        .tooltip("新对话")
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_over(cx);
                            this.enter(window, cx);
                        })),
                )
            })
            .child(
                Button::new("assistant-close")
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .accessibility_label("关闭 AI 助手")
                    .tooltip("关闭 (Alt+I)")
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
    }

    /// The model, and the others there are to choose from, of every service
    /// that has a key.
    fn model_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = prefs::current(cx);
        let service = prefs.service();
        let model = prefs.model(service).unwrap_or_default().to_owned();
        let name = prefs.name_of(service, &model).to_owned();
        let running = self.running.is_some();
        let this = cx.entity().downgrade();
        div().min_w_0().child(
            Button::new("assistant-model")
                .ghost()
                .small()
                .max_w_full()
                .label(name.clone())
                .caret()
                .disabled(running)
                .accessibility_label(format!("模型：{name}"))
                .dropdown_menu(move |menu, _, cx| {
                    let prefs = prefs::current(cx);
                    let mut menu = menu.scrollable(true).max_h(rems(24.)).max_w(rems(20.));
                    for each in Service::ALL {
                        let there = each == service
                            || super::asked(each, cx).is_some_and(|_| match each {
                                Service::Custom => prefs.address().is_some(),
                                _ => true,
                            });
                        if !there {
                            continue;
                        }
                        menu = menu.label(each.label());
                        let mut models: Vec<(String, String)> = prefs
                            .models(each)
                            .map(|(id, name)| (id.to_owned(), name.to_owned()))
                            .collect();
                        let chosen = prefs.model(each).unwrap_or_default().to_owned();
                        if !models.iter().any(|(id, _)| *id == chosen) && !chosen.is_empty() {
                            models.insert(0, (chosen.clone(), chosen.clone()));
                        }
                        for (id, name) in models {
                            let checked = each == service && id == model;
                            let this = this.clone();
                            menu = menu.item(MenuItem::new(name).checked(checked).on_click(
                                move |_, window, cx| {
                                    prefs::update(cx, |prefs| {
                                        prefs.choose_service(each);
                                        prefs.choose_model(each, &id);
                                    });
                                    let _ = this.update(cx, |this, cx| this.enter(window, cx));
                                },
                            ));
                        }
                    }
                    menu.separator()
                        .item(MenuItem::new("服务和密钥…").on_click(|_, _, cx| {
                            open_settings(Some(SettingsPage::Assistant), cx);
                        }))
                }),
        )
    }

    // ----- Before there is a key -------------------------------------------

    fn setting_up(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let service = prefs::current(cx).service();
        if keys::reading(service, cx) {
            return h_flex()
                .flex_1()
                .justify_center()
                .child(Spinner::new("assistant-reading").small())
                .into_any_element();
        }
        let noun = self.surface.noun();
        let form = self
            .form
            .get_or_insert_with(|| cx.new(|cx| ServiceForm::new(window, cx).narrow()))
            .clone();
        v_flex()
            .id("assistant-setup")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .py_5()
            .gap_6()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Sparkles)
                            .size_6()
                            .text_color(cx.theme().primary),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("填好密钥就能用"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "它能回答关于这份{noun}的问题，也能直接帮你改，改完一步就能撤销。"
                            )),
                    ),
            )
            .child(form)
            .test_support()
            .into_any_element()
    }

    // ----- The conversation ------------------------------------------------

    fn conversation(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.entries.is_empty() {
            return self.beginning(cx);
        }
        let this = cx.entity();
        ChatList::new("assistant-chat", &self.list, move |index, window, cx| {
            this.update(cx, |this, cx| this.entry(index, window, cx))
        })
        .label("和 AI 助手的对话")
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    /// What there is before the first question: what to ask, and who gets
    /// it.
    fn beginning(&self, cx: &mut Context<Self>) -> AnyElement {
        let service = prefs::current(cx).service();
        let muted = cx.theme().muted_foreground;
        let who = match service {
            Service::Custom => "你填的地址".to_owned(),
            _ => format!(" {}", service.company()),
        };
        let starters = self.surface.starters(cx).iter().enumerate();
        v_flex()
            .id("assistant-beginning")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .justify_end()
            .px_3()
            .pt_3()
            .pb_1()
            .gap_1()
            .child(
                div()
                    .px(BUTTON_INSET)
                    .pb_1()
                    .text_sm()
                    .text_color(muted)
                    .child("可以从这里开始："),
            )
            .children(starters.map(|(index, starter)| {
                let prompt = starter.prompt;
                h_flex().child(
                    Button::new(("assistant-starter", index))
                        .ghost()
                        .small()
                        .icon(starter.icon)
                        .label(starter.label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.prompt.update(cx, |box_, cx| {
                                box_.set_text(prompt, window, cx);
                                box_.focus(window, cx);
                            });
                        })),
                )
            }))
            .child(
                div()
                    .px(BUTTON_INSET)
                    .pt_2()
                    .text_size(CAPTION)
                    .line_height(relative(1.625))
                    .text_color(muted)
                    .child(format!(
                        "按下发送以后，你的话和下面选的内容会直接发给{who}。"
                    )),
            )
            .into_any_element()
    }

    fn entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let last = index + 1 == self.entries.len();
        let row = match self.entries.get(index) {
            Some(Entry::Asked { id, text, brought }) => {
                ChatMessage::new(("assistant-asked", *id), ChatRole::User)
                    .text(text.clone())
                    .copy_text(text.clone())
                    .child(
                        div()
                            .pt_1()
                            .text_caption()
                            .text_color(cx.theme().muted_foreground)
                            .child(brought.clone()),
                    )
                    .into_any_element()
            }
            Some(Entry::Note { id, text }) => {
                ChatMessage::new(("assistant-note", *id), ChatRole::System)
                    .text(text.clone())
                    .into_any_element()
            }
            Some(Entry::Answer(answer)) => self.answer(answer, last, window, cx),
            None => return div().into_any_element(),
        };
        div()
            .w_full()
            .min_w_0()
            .px_3()
            .when(last, |row| row.pb_3())
            .child(row)
            .into_any_element()
    }

    fn answer(
        &self,
        answer: &Answer,
        last: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = answer.id;
        let running = matches!(answer.end, End::Running(_));
        let words = answer.words(cx);
        let mut message = ChatMessage::new(("assistant-answer", id), ChatRole::Assistant)
            .streaming(running)
            .latest(last);
        for (index, part) in answer.parts.iter().enumerate() {
            let gap = index > 0;
            message = message.child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(gap, |it| it.pt_2())
                    .child(match part {
                        Part::Text(text) => Markdown::stream(text)
                            .on_link_click(ask_to_open)
                            .into_any_element(),
                        Part::Steps { steps, open } => {
                            let writing = running && index + 1 == answer.parts.len();
                            self.steps(id, index, steps, *open, writing, cx)
                        }
                    }),
            );
        }
        // Only the newest has buttons: the toolbar of an older one takes its
        // room from the words, and there is little of that here.
        if last && !running && !words.is_empty() {
            message = message.copy_text(words);
        }
        let failed = matches!(answer.end, End::Failed(..));
        if last && !running && !failed && self.can_ask_again(cx) {
            message = message.on_retry(cx.listener(|this, _, window, cx| {
                this.ask_again(window, cx);
            }));
        }
        let said = match &answer.end {
            End::Running(Doing::Waiting(seconds)) => Some(format!(
                "{} 现在忙，{seconds} 秒后再试。",
                prefs::current(cx).service().label()
            )),
            End::Running(_) | End::Done if !answer.parts.is_empty() || running => None,
            End::Running(_) | End::Done => Some("没有收到内容，可以再问一次。".into()),
            End::Stopped => Some("已停止。".into()),
            End::Cut => Some("太长了，没有写完。可以让它接着写。".into()),
            End::Refused(Some(why)) => Some(format!("它没有回答这个问题：{why}")),
            End::Refused(None) => Some("它没有回答这个问题。换个说法再问一次。".into()),
            End::TooManyRounds => {
                Some("步骤太多，先停在这里。看看改得对不对，可以让它接着做。".into())
            }
            End::Failed(..) => None,
        };
        let muted = cx.theme().muted_foreground;
        message = message.children(said.map(|said| {
            div()
                .pt_2()
                .text_size(CAPTION)
                .line_height(relative(1.625))
                .text_color(muted)
                .child(said)
        }));
        message = message.children(self.changes(answer, cx));
        let shown = !failed || !answer.parts.is_empty();
        v_flex()
            .w_full()
            .min_w_0()
            .when(shown, |column| column.child(message))
            .children(self.failure(answer, last, cx))
            .into_any_element()
    }

    /// What it read and what it changed, a line each; or one line for all of
    /// either, once there are many, which opens them.
    fn steps(
        &self,
        id: u64,
        index: usize,
        steps: &[Step],
        open: bool,
        writing: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let line = |step: &Step| {
            h_flex()
                .w_full()
                .min_w_0()
                .gap_1p5()
                .items_start()
                .text_size(CAPTION)
                .line_height(relative(1.625))
                .text_color(muted)
                .child(
                    div()
                        .flex_shrink_0()
                        .pt(rems(0.1875))
                        .child(Icon::new(step.kind.icon()).size(CAPTION)),
                )
                .child(div().min_w_0().child(step.said.clone()))
        };
        let mut column = v_flex().w_full().min_w_0().gap_0p5();
        for (kind, most, did) in [
            (StepKind::Read, MOST_READS, "读了"),
            (StepKind::Edit, MOST_EDITS, "改了"),
        ] {
            let of_kind: Vec<&Step> = steps.iter().filter(|step| step.kind == kind).collect();
            let many = of_kind.len() > most;
            if many {
                let key = SharedString::from(format!("assistant-steps-{id}-{index}-{did}"));
                column = column.child(
                    // Its arrow under the first letter of the answer.
                    h_flex().ml(rems(-0.75)).child(
                        Button::new(key)
                            .ghost()
                            .xsmall()
                            .icon(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .label(format!("{did} {} 处", of_kind.len()))
                            .accessibility_expanded(open)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.unfold(id, index);
                                cx.notify();
                            })),
                    ),
                );
            }
            if !many || open {
                column = column.children(of_kind.into_iter().map(line));
            } else if writing {
                // The one just done, while there are more to come.
                column = column.children(of_kind.last().map(|step| line(step)));
            }
        }
        column.into_any_element()
    }

    fn unfold(&mut self, id: u64, index: usize) {
        let answer = self.entries.iter_mut().find_map(|entry| match entry {
            Entry::Answer(answer) if answer.id == id => Some(answer),
            _ => None,
        });
        if let Some(Part::Steps { open, .. }) =
            answer.and_then(|answer| answer.parts.get_mut(index))
        {
            *open = !*open;
        }
    }

    /// How much it changed, and 撤销这次修改.
    fn changes(&self, answer: &Answer, cx: &mut Context<Self>) -> Option<AnyElement> {
        let edits = answer.edits();
        if edits == 0 || matches!(answer.end, End::Running(_)) {
            return None;
        }
        let request = answer.request;
        let muted = cx.theme().muted_foreground;
        let undo = if cfg!(target_os = "macos") {
            "Cmd+Z"
        } else {
            "Ctrl+Z"
        };
        let state = self.surface.request_state(request, cx);
        let said = match state {
            RequestState::Ready => format!("改了 {edits} 处"),
            RequestState::Covered => {
                format!("改了 {edits} 处。后来又有别的修改，要撤销请按 {undo} 一步步退。")
            }
            _ => "这次修改已经撤销。".into(),
        };
        Some(
            h_flex()
                .w_full()
                .min_w_0()
                .mt_3()
                .py_1()
                .pl_2p5()
                .pr_1()
                .gap_2()
                .rounded(neo_look::radius_md(cx))
                .border_1()
                .border_color(cx.theme().border)
                .text_size(CAPTION)
                .line_height(relative(1.625))
                .text_color(muted)
                .child(div().flex_1().min_w_0().py_0p5().child(said))
                .when(state == RequestState::Ready, |row| {
                    row.child(
                        Button::new(("assistant-take-back", answer.id))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Undo2)
                            .label("撤销这次修改")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.take_back(request, window, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn failure(&self, answer: &Answer, last: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let End::Failed(service, error) = &answer.end else {
            return None;
        };
        let settings = matches!(
            error.kind,
            ErrorKind::NoKey
                | ErrorKind::BadKey
                | ErrorKind::NotAllowed
                | ErrorKind::NoCredit
                | ErrorKind::NotFound
                | ErrorKind::Redirected
                | ErrorKind::Certificate
                | ErrorKind::Garbled
        );
        let detail = error.detail.clone().map(|detail| {
            div()
                .pt_1()
                .text_caption()
                .text_color(cx.theme().muted_foreground)
                .child(format!("对方的原话：{detail}"))
        });
        // Under the words and not beside them, which leaves them no room in
        // a sidebar.
        let buttons = h_flex()
            .pt_2()
            .gap_2()
            .flex_wrap()
            .when(last, |row| {
                row.child(
                    Button::new(("assistant-go-on", answer.id))
                        .outline()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("重试")
                        .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx))),
                )
            })
            .when(settings, |row| {
                row.child(
                    Button::new(("assistant-settings", answer.id))
                        .outline()
                        .small()
                        .label("打开 AI 设置")
                        .on_click(|_, _, cx| {
                            open_settings(Some(SettingsPage::Assistant), cx);
                        }),
                )
            });
        let message = ChatMessage::new(("assistant-failed", answer.id), ChatRole::Error)
            .text(error.said(*service))
            .children(detail)
            .when(last || settings, |message| message.child(buttons));
        Some(message.into_any_element())
    }

    // ----- The message box -------------------------------------------------

    fn message_box(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().flex_shrink_0().w_full().min_w_0().p_3().pt_2().child(
            PromptInput::new(&self.prompt)
                .accessibility_label("给 AI 助手的话")
                .tool(self.bring_button(cx)),
        )
    }

    /// What goes along with the next message, always in sight, and a menu to
    /// change it.
    fn bring_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let noun = self.surface.noun();
        let selected = self.surface.selected(cx);
        // What it comes to now: with nothing selected, everything.
        let now = match self.bring {
            Bring::Selected if selected.is_none() => Bring::Everything,
            bring => bring,
        };
        let (icon, what) = match now {
            Bring::Selected => (
                IconName::SquareDashedText,
                format!("选中的 {}", selected.clone().unwrap_or_default()),
            ),
            Bring::Everything => (IconName::FileText, format!("整篇{noun}")),
            Bring::Nothing => (IconName::EyeOff, format!("不带{noun}")),
        };
        let prefs = prefs::current(cx);
        let can_edit = prefs.service() != Service::Custom || prefs.custom_edits();
        let answers_only = self.answers_only || !can_edit;
        let label = match now {
            Bring::Nothing => what,
            _ if answers_only => format!("{what}，只回答"),
            _ => what,
        };
        let this = cx.entity().downgrade();
        let button = Button::new("assistant-bring")
            .ghost()
            .small()
            .icon(icon)
            .label(label.clone())
            .caret()
            .accessibility_label(format!("这次带上：{label}"))
            .tooltip("这次发给 AI 的内容")
            .dropdown_menu(move |menu, _, _| {
                let choose = |bring: Bring| {
                    let this = this.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| {
                            this.bring = bring;
                            this.enter(window, cx);
                            cx.notify();
                        });
                    }
                };
                let toggle = this.clone();
                menu.label("这次带上")
                    .item(
                        MenuItem::new("选中的内容")
                            .description(match &selected {
                                Some(count) => SharedString::from(format!("现在选中了 {count}")),
                                None => format!("先在{noun}里选中一些内容").into(),
                            })
                            .checked(now == Bring::Selected)
                            .disabled(selected.is_none())
                            .on_click(choose(Bring::Selected)),
                    )
                    .item(
                        MenuItem::new(format!("整篇{noun}"))
                            .checked(now == Bring::Everything)
                            .on_click(choose(Bring::Everything)),
                    )
                    .item(
                        MenuItem::new(format!("不带{noun}"))
                            .description("它看不到也改不了")
                            .checked(now == Bring::Nothing)
                            .on_click(choose(Bring::Nothing)),
                    )
                    .separator()
                    .item(
                        MenuItem::new(format!("可以改{noun}"))
                            .checked(!answers_only)
                            .disabled(!can_edit)
                            .on_click(move |_, window, cx| {
                                let _ = toggle.update(cx, |this, cx| {
                                    this.answers_only = !this.answers_only;
                                    this.enter(window, cx);
                                    cx.notify();
                                });
                            }),
                    )
            })
            // Over the box, at the bottom of the window as it is.
            .anchor(Anchor::BottomLeft);
        // Its icon under the first word of the message, as far as the ring it
        // has with the focus stays inside the box.
        div().ml(rems(-0.625)).child(button)
    }
}

/// A link in an answer opens only after the user has seen where it goes: the
/// address may carry something of the file with it.
fn ask_to_open(address: &SharedString, window: &mut Window, cx: &mut App) {
    let address = address.clone();
    let web = ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| address.to_lowercase().starts_with(scheme));
    if !web {
        return;
    }
    Confirm::new("打开这个链接？", "打开", "取消")
        .detail(format!("AI 写的链接，先看清楚地址再打开：\n{address}"))
        .ask(window, cx, move |_, cx| cx.open_url(&address));
}
