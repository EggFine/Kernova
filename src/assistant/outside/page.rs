//! 设置 → 外接工具: the servers there are, and the form that adds one or
//! changes it.

use super::advice::words;
use super::editor::{Done, ServerForm};
use super::server::{OutsideServer, Place};
use crate::assistant::{keys, prefs};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_connect::command_line;
use neo_look::{BODY, CAPTION, radius_lg};
use neo_ui::{Button, Confirm, EmptyState, Switch};

pub(crate) struct OutsideSettings {
    /// The form, while one is added or changed.
    form: Option<(Entity<ServerForm>, Subscription)>,
    /// What could not be done, said over the list.
    said: Option<SharedString>,
}

impl OutsideSettings {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        keys::read(cx);
        OutsideSettings {
            form: None,
            said: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn form(&self) -> Option<Entity<ServerForm>> {
        self.form.as_ref().map(|(form, _)| form.clone())
    }

    /// Opens the form: for a new one, or to change `server`.
    fn open(&mut self, server: Option<OutsideServer>, window: &mut Window, cx: &mut Context<Self>) {
        self.said = None;
        let form = cx.new(|cx| ServerForm::new(server, window, cx));
        let done = cx.subscribe_in(&form, window, |this, _, _: &Done, _, cx| {
            this.form = None;
            cx.notify();
        });
        self.form = Some((form, done));
        cx.notify();
    }

    fn ask_to_remove(server: &OutsideServer, window: &mut Window, cx: &mut Context<Self>) {
        let (id, names) = (server.id.clone(), server.place.key_names());
        let detail = match names.is_empty() {
            true => "AI 助手马上就不能再用它。",
            false => "AI 助手马上就不能再用它，它的密钥也从这台电脑上删掉。",
        };
        let this = cx.entity().downgrade();
        Confirm::new(format!("删除“{}”？", server.name), "删除", "取消")
            .detail(detail)
            .dangerous()
            .ask(window, cx, move |_, cx| {
                let _ = this.update(cx, |this, cx| this.remove(&id, cx));
            });
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let servers = prefs::current(cx).outside().to_vec();
        let Some(server) = servers.iter().find(|server| server.id == id) else {
            return;
        };
        super::change(cx, |servers| servers.retain(|server| server.id != id));
        let gone = keys::forget_server(server, cx);
        cx.spawn(async move |this, cx| {
            if !gone.await {
                let _ = this.update(cx, |this, cx| {
                    let said = format!(
                        "{}里的密钥没能删掉，请在那里自己删一次。",
                        keys::store_label()
                    );
                    this.said = Some(said.into());
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn row(&self, server: &OutsideServer, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let id = SharedString::from(server.id.clone());
        let (icon, at) = match &server.place {
            Place::Web { .. } => (IconName::Globe, server.place.who()),
            Place::Program { command, args, .. } => {
                (IconName::SquareTerminal, command_line(command, args))
            }
        };
        let changed = server.tools.iter().filter(|tool| tool.has_changed).count();
        let usable = server.tools.len() - changed;
        let count = match server.is_off {
            true => "关着".to_owned(),
            false => format!("给 AI 用 {usable} 个工具"),
        };
        let switched = id.clone();
        let (opened, removed) = (server.clone(), server.clone());
        v_flex()
            .id(("outside-server", hash(&server.id)))
            .w_full()
            .gap_2()
            .p_3()
            .rounded(radius_lg(cx))
            .border_1()
            .border_color(theme.border)
            .bg(neo_look::card(cx))
            // In a narrow window the buttons go under the words.
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_2()
                    .child(
                        h_flex()
                            .flex_grow_1()
                            .flex_basis(rems(14.))
                            .min_w_0()
                            .gap_3()
                            .child(Icon::new(icon).size_4().flex_none().text_color(muted))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(BODY)
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate()
                                            .child(server.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(CAPTION)
                                            .text_color(muted)
                                            .truncate()
                                            .child(at),
                                    )
                                    .child(div().text_size(CAPTION).text_color(muted).child(count)),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .ml_auto()
                            .gap_3()
                            .child(
                                Button::new(ElementId::from(format!("outside-edit-{id}")))
                                    .outline()
                                    .small()
                                    .label("设置")
                                    .accessibility_label(format!("设置“{}”", server.name))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open(Some(opened.clone()), window, cx);
                                    })),
                            )
                            .child(
                                Button::new(ElementId::from(format!("outside-remove-{id}")))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Trash)
                                    .tooltip("删除")
                                    .accessibility_label(format!("删除“{}”", server.name))
                                    .on_click(cx.listener(move |_, _, window, cx| {
                                        Self::ask_to_remove(&removed, window, cx);
                                    })),
                            )
                            .child(
                                Switch::new(ElementId::from(format!("outside-on-{id}")))
                                    .checked(!server.is_off)
                                    .accessibility_label(format!("让 AI 助手用“{}”", server.name))
                                    .on_click(cx.listener(move |_, on: &bool, _, cx| {
                                        let on = *on;
                                        super::change(cx, |servers| {
                                            let mut servers = servers.iter_mut();
                                            if let Some(server) =
                                                servers.find(|server| server.id == *switched)
                                            {
                                                server.is_off = !on;
                                            }
                                        });
                                    })),
                            ),
                    ),
            )
            .when(changed > 0, |row| {
                row.child(warning(
                    format!(
                        "{changed} 个工具的说明跟你选的时候不一样了，已经停用。点“设置”看过再开。"
                    ),
                    cx,
                ))
            })
            .into_any_element()
    }
}

/// A line that warns.
pub(super) fn warning(said: impl Into<SharedString>, cx: &App) -> AnyElement {
    line(IconName::TriangleAlert, cx.theme().warning, said, cx)
}

/// The same of what should not be there at all.
pub(super) fn alarm(said: impl Into<SharedString>, cx: &App) -> AnyElement {
    line(IconName::ShieldAlert, cx.theme().danger, said, cx)
}

fn line(icon: IconName, colour: Hsla, said: impl Into<SharedString>, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap_2()
        .text_size(CAPTION)
        .line_height(relative(1.625))
        .text_color(cx.theme().foreground)
        .child(
            Icon::new(icon)
                .size(rems(0.875))
                .mt(rems(0.1875))
                .flex_none()
                .text_color(colour),
        )
        .child(div().flex_1().min_w_0().child(said.into()))
        .into_any_element()
}

fn hash(id: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// Whether two command lines start the same program with the same words.
pub(super) fn is_same_line(a: &str, b: &str) -> bool {
    words(a) == words(b)
}

impl Render for OutsideSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((form, _)) = &self.form {
            return form.clone().into_any_element();
        }
        let muted = cx.theme().muted_foreground;
        let servers = prefs::current(cx).outside().to_vec();
        let add = |label: &'static str, cx: &mut Context<Self>| {
            Button::new("outside-add")
                .primary()
                .icon(IconName::Plus)
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx)))
        };
        let page = v_flex().id("outside").test_support().w_full().gap_4();
        if servers.is_empty() {
            return page
                .child(
                    EmptyState::new("还没有外接工具")
                        .icon(IconName::Plug)
                        .description(
                            "让 AI 助手用外面的服务和程序，比如查 GitHub 上的议题、翻你的资料文件夹。\
                             支持 MCP 的都能接。要用的时候先给你看发给谁、发什么，你点了才发。",
                        )
                        .action(add("加一个", cx)),
                )
                .into_any_element();
        }
        let more = add("再加一个", cx);
        let rows: Vec<AnyElement> = servers.iter().map(|server| self.row(server, cx)).collect();
        page.child(
            div()
                .text_size(BODY)
                .text_color(muted)
                .child("AI 助手要用哪个，先给你看发给谁、发什么，你点了才发。新加和改动从下一个对话开始生效，关掉和删除马上生效。"),
        )
        .children(self.said.clone().map(|said| warning(said, cx)))
        .child(v_flex().w_full().gap_2().children(rows))
        .child(h_flex().child(more))
        .into_any_element()
    }
}
