//! The form that says which service answers, with which key and which model:
//! the page 设置 → AI, and what the sidebar shows until there is a key.
//!
//! 保存并检查 asks the service for its models, which costs nothing and
//! sends nothing but the key, and keeps the key only once the service takes
//! it. Everything else is kept as it is chosen.

use super::{keys, prefs};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_ai::{Address, AiError, Endpoint, ErrorKind, Key, Models, Service};
use neo_look::{BODY, CAPTION};
use neo_ui::settings::SettingRow;
use neo_ui::{
    Button, ComboBox, ComboFilter, Confirm, InlineErrorAlert, Input, Segmented, Select,
    SelectOption, Switch, separator,
};
use std::rc::Rc;

/// Servers people run or use, whose addresses few know by heart.
const KNOWN_SERVERS: [(&str, &str); 3] = [
    ("Ollama", "http://localhost:11434/v1"),
    ("LM Studio", "http://localhost:1234/v1"),
    ("DeepSeek", "https://api.deepseek.com"),
];

/// Where a key to a service is made.
fn key_page(service: Service) -> Option<&'static str> {
    match service {
        Service::Claude => Some("https://platform.claude.com/settings/keys"),
        Service::OpenAi => Some("https://platform.openai.com/api-keys"),
        Service::Custom => None,
    }
}

/// A field of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Address,
    Key,
}

/// What the last check found, until something changes.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    Good(SharedString),
    /// What is typed cannot be right; said under its field.
    Typed(Field, SharedString),
    Bad {
        what: SharedString,
        /// The service's own words, if it said something.
        detail: Option<SharedString>,
        /// Whether the key may well be right, as when there is no network,
        /// and 仍然保存 is offered.
        unproven: bool,
    },
}

impl Said {
    fn bad(what: impl Into<SharedString>) -> Self {
        Said::Bad {
            what: what.into(),
            detail: None,
            unproven: false,
        }
    }
}

/// What a check asks with, and what is kept if it goes well.
#[derive(Clone)]
struct Asked {
    service: Service,
    endpoint: Endpoint,
    /// A key just typed in, still to be kept.
    typed: Option<Key>,
}

pub(crate) struct ServiceForm {
    key: Entity<InputState>,
    /// The service the key field is for: another may be chosen in another
    /// window while a key is typed here.
    key_for: Service,
    address: Entity<InputState>,
    /// Another key is being typed in, over the one kept.
    replacing: bool,
    /// The key being typed is shown.
    shown: bool,
    checking: bool,
    /// Counts the checks, to tell an answer to one given up.
    checks: usize,
    said: Option<Said>,
    /// The models of a service as the select takes them, made anew when
    /// they change.
    models: (Service, Rc<[SelectOption<SharedString>]>),
    /// In the sidebar, where a name and its control never share a line.
    narrow: bool,
    _subscriptions: Vec<Subscription>,
}

impl ServiceForm {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        keys::read(cx);
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("http://localhost:11434/v1")
                .default_value(
                    prefs::current(cx)
                        .address()
                        .map_or_else(String::new, |address| address.as_str().to_owned()),
                )
        });
        let on_address = cx.subscribe_in(&address, window, Self::typed);
        let mut form = ServiceForm {
            key: cx.new(|cx| InputState::new(window, cx)),
            key_for: prefs::current(cx).service(),
            address,
            replacing: false,
            shown: false,
            checking: false,
            checks: 0,
            said: None,
            models: (Service::default(), Rc::new([])),
            narrow: false,
            _subscriptions: vec![on_address],
        };
        form.clear_key(window, cx);
        form
    }

    /// For the sidebar.
    pub(super) fn narrow(mut self) -> Self {
        self.narrow = true;
        self
    }

    /// An empty field for a key. A new one, so that nothing typed before
    /// comes back with Ctrl+Z.
    fn clear_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("粘贴密钥")
        });
        self.key_for = prefs::current(cx).service();
        self.shown = false;
        self.replacing = false;
        let on_key = cx.subscribe_in(&self.key, window, Self::typed);
        self._subscriptions.truncate(1);
        self._subscriptions.push(on_key);
    }

    fn typed(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // What was said was of the text before.
            InputEvent::Change => {
                self.give_up();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.check(window, cx),
            _ => {}
        }
    }

    /// Lets go of a check under way and of what the last one said.
    fn give_up(&mut self) {
        self.checks += 1;
        self.checking = false;
        self.said = None;
    }

    fn choose_service(&mut self, service: Service, window: &mut Window, cx: &mut Context<Self>) {
        if prefs::current(cx).service() == service {
            return;
        }
        prefs::update(cx, |prefs| prefs.choose_service(service));
        self.follow_service(window, cx);
    }

    /// Lets go of a key typed for another service than the one chosen now.
    fn follow_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_for != prefs::current(cx).service() {
            self.give_up();
            self.clear_key(window, cx);
        }
    }

    /// Whether the key field is there, and not the line on the key kept.
    fn is_typing(&self, service: Service, cx: &App) -> bool {
        self.replacing || keys::key(service, cx).is_none()
    }

    /// What the form asks with now, or what is wrong with what is typed.
    fn asked(&self, cx: &App) -> Result<Asked, Said> {
        let service = prefs::current(cx).service();
        let address = match service {
            Service::Custom => Some(
                Address::parse(&self.address.read(cx).value())
                    .map_err(|problem| Said::Typed(Field::Address, problem.said().into()))?,
            ),
            _ => None,
        };
        let typed = self.key.read(cx).value();
        let typed = match typed.trim() {
            _ if !self.is_typing(service, cx) => None,
            "" => None,
            text => Some(Key::parse(text).ok_or_else(|| {
                let what =
                    "这不像一个密钥：里面不能有空格、换行和中文。从服务商的网站重新复制一次。";
                Said::Typed(Field::Key, what.into())
            })?),
        };
        // A key kept for another address is not this one's.
        let same_address = address == prefs::current(cx).address();
        let kept = || {
            keys::key(service, cx)
                .filter(|_| !self.replacing && (address.is_none() || same_address))
        };
        let key = typed.clone().or_else(kept);
        let endpoint = match (address, key) {
            (Some(address), key) => Endpoint::custom(address, key),
            (None, Some(key)) => {
                Endpoint::new(service, key).ok_or_else(|| Said::bad("这个服务还不能用。"))?
            }
            (None, None) => return Err(Said::Typed(Field::Key, "先把密钥粘贴到这里。".into())),
        };
        Ok(Asked {
            service,
            endpoint,
            typed,
        })
    }

    /// 保存并检查.
    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.follow_service(window, cx);
        self.give_up();
        cx.notify();
        let asked = match self.asked(cx) {
            Ok(asked) => asked,
            Err(said) => {
                self.said = Some(said);
                self.point_out(window, cx);
                return;
            }
        };
        self.checking = true;
        let check = self.checks;
        let endpoint = asked.endpoint.clone();
        let models = cx.background_spawn(async move { kernova_ai::models(&endpoint) });
        cx.spawn_in(window, async move |this, cx| {
            let found = models.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.checks == check {
                    this.checked(asked, found, window, cx);
                }
            });
        })
        .detach();
    }

    /// What the check found: keeps what is worth keeping and says it.
    fn checked(
        &mut self,
        asked: Asked,
        found: Result<Models, AiError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        cx.notify();
        let service = asked.service;
        let error = match found {
            Ok(found) => {
                self.keep(&asked, Some(&found.address), window, cx);
                prefs::update(cx, |prefs| prefs.found(service, &found.models));
                self.said = Some(match found.models.len() {
                    0 => Said::bad("连上了，但是它一个模型都没有。先在那边装一个模型。"),
                    count => Said::Good(format!("连上了，有 {count} 个模型可以选。").into()),
                });
                return;
            }
            Err(error) => error,
        };
        // The service knows the key; it only would not list its models.
        let known = matches!(
            error.kind,
            ErrorKind::NotAllowed | ErrorKind::NoCredit | ErrorKind::Limited
        );
        // Many servers answer questions and have no list.
        let no_list = service == Service::Custom
            && matches!(error.kind, ErrorKind::NotFound | ErrorKind::BadRequest);
        let what = match error.kind {
            ErrorKind::NotAllowed => {
                "密钥已保存。它没有权限列出模型，模型名请在下面自己填。".to_owned()
            }
            _ if no_list => "地址已保存。它没有给出模型列表，模型名请在下面自己填。".to_owned(),
            _ if known => format!("密钥已保存。{}", error.said(service)),
            _ => error.said(service),
        };
        if known || no_list {
            self.keep(&asked, None, window, cx);
        }
        self.said = Some(Said::Bad {
            what: what.into(),
            detail: error.detail.clone().map(Into::into),
            unproven: matches!(
                error.kind,
                ErrorKind::Offline | ErrorKind::Timeout | ErrorKind::Busy
            ),
        });
    }

    /// Keeps the key typed and the address, the one that answered if it is
    /// another.
    fn keep(
        &mut self,
        asked: &Asked,
        answered: Option<&Address>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let service = asked.service;
        let address = (service == Service::Custom)
            .then(|| answered.unwrap_or(asked.endpoint.address()).clone());
        if let Some(address) = &address {
            prefs::update(cx, |prefs| prefs.set_address(address));
            self.address.update(cx, |input, cx| {
                input.set_value(address.as_str().to_owned(), window, cx)
            });
        }
        match asked.endpoint.key() {
            Some(key) => {
                // Kept again with another address too, as it is kept for it.
                keys::keep(service, key.clone(), address.as_ref(), cx).detach();
            }
            None => keys::forget(service, cx).detach(),
        }
        if asked.typed.is_some() {
            self.clear_key(window, cx);
        }
    }

    /// 仍然保存: keeps what could not be checked.
    fn keep_unproven(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.asked(cx) {
            Ok(asked) => {
                self.give_up();
                self.keep(&asked, None, window, cx);
                self.said = Some(Said::Good("已保存，还没有检查过。".into()));
            }
            Err(said) => {
                self.said = Some(said);
                self.point_out(window, cx);
            }
        }
        cx.notify();
    }

    /// Goes to the field that is wrong.
    fn point_out(&self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.said {
            Some(Said::Typed(Field::Address, _)) => &self.address,
            Some(Said::Typed(Field::Key, _)) => &self.key,
            _ => return,
        };
        field.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 删除, after asking: a key is shown once by the service that makes it.
    fn ask_to_forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let service = prefs::current(cx).service();
        let this = cx.entity().downgrade();
        Confirm::new(format!("删除 {} 的密钥？", service.label()), "删除", "取消")
            .detail("只从这台电脑上删掉，在服务商那边它仍然有效。以后要用，得重新粘贴。")
            .dangerous()
            .ask(window, cx, move |window, cx| {
                let _ = this.update(cx, |this, cx| this.forget(service, window, cx));
            });
    }

    fn forget(&mut self, service: Service, window: &mut Window, cx: &mut Context<Self>) {
        self.give_up();
        self.clear_key(window, cx);
        let gone = keys::forget(service, cx);
        cx.spawn(async move |this, cx| {
            if !gone.await {
                let _ = this.update(cx, |this, cx| {
                    this.said = Some(Said::bad(format!(
                        "{}里的密钥没能删掉，请在那里自己删一次。",
                        keys::store_label()
                    )));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn field(&self, address: bool) -> Entity<InputState> {
        if address {
            self.address.clone()
        } else {
            self.key.clone()
        }
    }

    #[cfg(test)]
    pub(super) fn said_now(&self) -> impl std::fmt::Debug + use<> {
        self.said.clone()
    }

    /// The models as the select takes them, the same `Rc` until they change.
    fn options(
        &mut self,
        service: Service,
        prefs: &prefs::AiPrefs,
    ) -> Rc<[SelectOption<SharedString>]> {
        let (of, options) = &self.models;
        let same = *of == service
            && options.len() == prefs.models(service).count()
            && options
                .iter()
                .zip(prefs.models(service))
                .all(|(option, (id, name))| {
                    option.value().as_ref() == id && option.label().as_ref() == name
                });
        if !same {
            let options = prefs
                .models(service)
                .map(|(id, name)| {
                    SelectOption::new(SharedString::from(id.to_owned()), name.to_owned())
                })
                .collect();
            self.models = (service, options);
        }
        self.models.1.clone()
    }
}

// ----- How it looks -----------------------------------------------------------------

impl ServiceForm {
    fn service_row(&self, service: Service, cx: &mut Context<Self>) -> SettingRow {
        let chosen = Service::ALL
            .iter()
            .position(|each| *each == service)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let segments = Service::ALL
            .into_iter()
            .fold(Segmented::new("ai-service"), |segments, service| {
                segments.child(service.label())
            })
            .selected_index(chosen)
            .on_click(move |index: &usize, window, cx| {
                if let Some(service) = Service::ALL.get(*index).copied() {
                    let _ = this.update(cx, |this, cx| this.choose_service(service, window, cx));
                }
            });
        SettingRow::new("服务商").control(segments).stacked()
    }

    fn address_row(&self, cx: &mut Context<Self>) -> SettingRow {
        let servers = KNOWN_SERVERS.into_iter().map(|(name, address)| {
            Button::new(SharedString::from(format!("ai-server-{name}")))
                .outline()
                .small()
                .label(name)
                .tooltip(address)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.give_up();
                    this.address
                        .update(cx, |input, cx| input.set_value(address, window, cx));
                    cx.notify();
                }))
        });
        SettingRow::new("地址")
            .note("支持 OpenAI Chat Completions 接口的都可以，本机运行的也行。")
            .control(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(Input::new(&self.address).accessibility_label("服务的地址"))
                    .children(self.said_under(Field::Address, cx))
                    .child(h_flex().flex_wrap().gap_2().children(servers)),
            )
            .stacked()
    }

    fn key_row(&self, service: Service, cx: &mut Context<Self>) -> SettingRow {
        let typing = self.is_typing(service, cx);
        let note = match service {
            Service::Custom => format!(
                "本机的服务一般不用填。填了会存在{}里。",
                keys::store_label()
            ),
            _ => format!(
                "存在这台电脑的{}里，不写进文档和设置文件。",
                keys::store_label()
            ),
        };
        let control = if keys::reading(service, cx) {
            div()
                .text_size(BODY)
                .text_color(cx.theme().muted_foreground)
                .child(format!("正在从{}里读取…", keys::store_label()))
                .into_any_element()
        } else if typing {
            self.key_field(service, cx).into_any_element()
        } else {
            self.key_kept(service, cx).into_any_element()
        };
        SettingRow::new("密钥")
            .note(note)
            .control(control)
            .stacked()
    }

    /// The field a key is pasted into, and what to do with it.
    fn key_field(&self, service: Service, cx: &mut Context<Self>) -> Div {
        let shown = self.shown;
        let reveal = Button::new("ai-key-reveal")
            .ghost()
            .xsmall()
            .icon(if shown {
                IconName::EyeOff
            } else {
                IconName::Eye
            })
            .tooltip(if shown {
                "隐藏密钥"
            } else {
                "显示密钥"
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.shown = !this.shown;
                let masked = !this.shown;
                this.key
                    .update(cx, |input, cx| input.set_masked(masked, window, cx));
                cx.notify();
            }));
        let replacing = self.replacing;
        v_flex()
            .w_full()
            .gap_2()
            .child(
                Input::new(&self.key)
                    .accessibility_label(format!("{} 的密钥", service.label()))
                    .suffix(reveal),
            )
            .children(self.said_under(Field::Key, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(self.check_button("保存并检查", cx).primary())
                    .when(replacing, |row| {
                        row.child(
                            Button::new("ai-key-keep-old")
                                .outline()
                                .label("取消")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.give_up();
                                    this.clear_key(window, cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .children(key_page(service).map(|page| {
                        Button::new("ai-key-page")
                            .ghost()
                            .icon(IconName::ExternalLink)
                            .label(format!("去 {} 创建密钥", service.company()))
                            .tooltip("在浏览器里打开")
                            .on_click(move |_, _, cx| cx.open_url(page))
                    })),
            )
    }

    /// The key kept: which it is, and 检查, 换一个 and 删除.
    fn key_kept(&self, service: Service, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, good) = (theme.muted_foreground, theme.success);
        let ending = keys::key(service, cx)
            .and_then(|key| key.ending().map(|end| format!("（结尾是 {end}）")))
            .unwrap_or_default();
        let this_run = keys::only_this_run(service, cx);
        let (icon, colour, text) = if this_run {
            (
                IconName::TriangleAlert,
                theme.warning,
                format!(
                    "{}用不了，密钥{ending}只在这次运行里有效，关掉 Kernova 以后要重新填。",
                    keys::store_label()
                ),
            )
        } else {
            (IconName::CircleCheck, good, format!("已保存{ending}"))
        };
        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(
                        Icon::new(icon)
                            .size_4()
                            .mt(rems(0.125))
                            .flex_shrink_0()
                            .text_color(colour),
                    )
                    .child(
                        div()
                            .id("ai-key-kept")
                            .min_w_0()
                            .text_size(BODY)
                            .when(this_run, |text| text.text_color(muted))
                            .child(text.clone())
                            .aria_label(text)
                            .test_support(),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(self.check_button("检查", cx).outline())
                    .child(
                        Button::new("ai-key-replace")
                            .outline()
                            .label("换一个")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.give_up();
                                this.clear_key(window, cx);
                                this.replacing = true;
                                this.key.update(cx, |input, cx| input.focus(window, cx));
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("ai-key-forget")
                            .danger()
                            .label("删除")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.ask_to_forget(window, cx)),
                            ),
                    ),
            )
    }

    fn check_button(&self, label: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new("ai-check")
            .label(label)
            .loading(self.checking)
            .on_click(cx.listener(|this, _, window, cx| this.check(window, cx)))
    }

    /// What is wrong with what is typed in `field`, under it.
    fn said_under(&self, field: Field, cx: &App) -> Option<AnyElement> {
        let Some(Said::Typed(at, text)) = &self.said else {
            return None;
        };
        (*at == field).then(|| {
            div()
                .id("ai-said")
                .role(Role::Alert)
                .text_size(CAPTION)
                .line_height(relative(1.625))
                .text_color(cx.theme().danger)
                .child(text.clone())
                .aria_label(text.clone())
                .test_support()
                .into_any_element()
        })
    }

    /// What the last check said.
    fn said(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.said.as_ref()? {
            Said::Typed(..) => None,
            Said::Good(text) => {
                let good = cx.theme().success;
                Some(
                    h_flex()
                        .id("ai-said")
                        .role(Role::Status)
                        .items_start()
                        .gap_2()
                        .text_size(BODY)
                        .child(
                            Icon::new(IconName::CircleCheck)
                                .size_4()
                                .mt(rems(0.125))
                                .flex_shrink_0()
                                .text_color(good),
                        )
                        .child(div().min_w_0().child(text.clone()))
                        .aria_label(text.clone())
                        .test_support()
                        .into_any_element(),
                )
            }
            Said::Bad {
                what,
                detail,
                unproven,
            } => Some(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        InlineErrorAlert::new("ai-said")
                            .title(what.clone())
                            .detail_opt(detail.clone()),
                    )
                    .when(*unproven, |said| {
                        said.child(
                            h_flex().child(
                                Button::new("ai-keep-unproven")
                                    .outline()
                                    .label("仍然保存")
                                    .tooltip("先存下来，等网络好了再检查")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.keep_unproven(window, cx)
                                    })),
                            ),
                        )
                    })
                    .into_any_element(),
            ),
        }
    }

    fn model_row(&mut self, service: Service, wide: bool, prefs: &prefs::AiPrefs) -> SettingRow {
        let options = self.options(service, prefs);
        let model = prefs.model(service).unwrap_or_default().to_owned();
        let row = SettingRow::new("模型");
        // A list of its own names, or a name typed in: a server of one's own
        // may have models it does not list.
        if options.is_empty() || service == Service::Custom {
            let names: Rc<[SharedString]> = options
                .iter()
                .map(|option| option.value().clone())
                .collect();
            let field = ComboBox::new("ai-model", model)
                .suggestions(names)
                .filter(ComboFilter::Contains)
                .accessibility_label("模型")
                .on_commit(move |text, _, cx| {
                    let text = text.trim().to_owned();
                    prefs::update(cx, |prefs| prefs.choose_model(service, &text));
                    Ok(())
                })
                .w(rems(18.));
            return row
                .note(if options.is_empty() {
                    "填服务商那边写的模型名。"
                } else {
                    "从列表里选，或者自己填名字。"
                })
                .control(field)
                .wide(wide);
        }
        let shown = options
            .iter()
            .any(|option| option.value().as_ref() == model)
            .then(|| SharedString::from(model.clone()));
        row.control(
            Select::new("ai-model", options.clone())
                .selected(shown)
                .shown_text(model)
                .searchable(options.len() > 10)
                .accessibility_label("模型")
                .on_change(move |model: &SharedString, _, cx| {
                    let model = model.clone();
                    prefs::update(cx, |prefs| prefs.choose_model(service, &model));
                })
                .w(rems(18.)),
        )
        .wide(wide)
    }

    fn edits_row(&self, prefs: &prefs::AiPrefs, wide: bool) -> SettingRow {
        SettingRow::new("让它改打开的文件")
            .note("要模型支持工具调用。回答总是出错的话，关掉试试，关掉以后它只回答问题。")
            .control(
                Switch::new("ai-custom-edits")
                    .checked(prefs.custom_edits())
                    .accessibility_label("让它改打开的文件")
                    .on_click(|on: &bool, _, cx| {
                        let on = *on;
                        prefs::update(cx, |prefs| prefs.set_custom_edits(on));
                    }),
            )
            .wide(wide)
    }
}

impl Render for ServiceForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_service(window, cx);
        let prefs = prefs::current(cx);
        let service = prefs.service();
        // As the settings' own pages do, a name and its control share a line
        // where there is room.
        let wide = !self.narrow && window.viewport_size().width >= window.rem_size() * 46.;
        let custom = service == Service::Custom;
        let ready = keys::key(service, cx).is_some() || (custom && prefs.address().is_some());
        let privacy = match service {
            Service::Custom => "只有你在 AI 助手里按下发送，内容才会从这台电脑直接发到你填的地址，\
                                不经过别的服务器。"
                .to_owned(),
            _ => format!(
                "只有你在 AI 助手里按下发送，内容才会从这台电脑直接发给 {company}，\
                 不经过别的服务器。费用由 {company} 按用量收。",
                company = service.company()
            ),
        };
        v_flex()
            .id("ai-form")
            .w_full()
            .gap_6()
            .child(self.service_row(service, cx))
            .child(separator(cx))
            .when(custom, |form| form.child(self.address_row(cx)))
            .child(self.key_row(service, cx))
            .children(self.said(cx))
            .when(ready, |form| {
                form.child(separator(cx))
                    .child(self.model_row(service, wide, &prefs))
                    .when(custom, |form| form.child(self.edits_row(&prefs, wide)))
            })
            .child(
                div()
                    .text_size(CAPTION)
                    .line_height(relative(1.625))
                    .text_color(cx.theme().muted_foreground)
                    .child(privacy),
            )
    }
}
