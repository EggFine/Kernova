//! The form for one server: where it is, its keys, a try whether it answers,
//! and which of its tools the assistant gets. Nothing is started before the
//! user has said that they trust the program, and nothing is kept before
//! 保存.

use super::advice::{Advice, advice, words};
use super::page::{alarm, is_same_line, warning};
use super::paste::{self, What, is_key_name, line_of};
use super::server::{ChosenTool, OutsideServer, Place};
use super::{MAX_OFFERED, change};
use crate::assistant::{keys, prefs};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_ai::{Address, Key};
use kernova_connect::{Connected, LeftOut, Problem, Tool, Web, connect};
use neo_look::{BODY, CAPTION, radius_lg};
use neo_ui::settings::SettingRow;
use neo_ui::{Button, Checkbox, Confirm, InlineErrorAlert, Input, Segmented, Tag, separator};
use std::time::{SystemTime, UNIX_EPOCH};

/// More tools than this are not all chosen from the start: a model chooses
/// worse among many.
const FEW: usize = 10;

/// The form is done with, saved or not.
pub(crate) struct Done;

/// Where the server is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Web,
    Program,
}

/// Something a program finds in its environment.
struct Setting {
    id: u64,
    name: Entity<InputState>,
    value: Entity<InputState>,
    is_key: bool,
    _changed: [Subscription; 2],
}

/// Which field something is said of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Address,
    Key,
    Header,
    Line,
    Settings,
}

/// A field that is wrong, and why.
type Wrong = (Field, SharedString);

/// Where the server is, and the keys typed in for it by their names.
type Filled = (Place, Vec<(String, Key)>);

/// How far the try is.
enum Trying {
    Not,
    /// Dropping it gives up, and ends a program that was started.
    Busy {
        _task: Task<()>,
    },
    Failed(Problem),
    Found(Found),
}

/// What the server has.
struct Found {
    tools: Vec<Listed>,
    left_out: Vec<LeftOut>,
}

/// A tool to choose or not.
struct Listed {
    tool: ChosenTool,
    is_chosen: bool,
    /// It was chosen before, and the server says something else of it now.
    has_changed: bool,
    is_open: bool,
}

pub(crate) struct ServerForm {
    /// The one that is changed.
    old: Option<OutsideServer>,
    kind: Kind,
    name: Entity<InputState>,
    address: Entity<InputState>,
    key: Entity<InputState>,
    header: Entity<InputState>,
    line: Entity<InputState>,
    settings: Vec<Setting>,
    next_setting: u64,
    wrong: Option<Wrong>,
    /// What came of 从剪贴板填.
    pasted: Option<SharedString>,
    trying: Trying,
    _changed: Vec<Subscription>,
}

impl EventEmitter<Done> for ServerForm {}

fn field(
    placeholder: &'static str,
    value: String,
    window: &mut Window,
    cx: &mut Context<ServerForm>,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

impl ServerForm {
    pub(super) fn new(
        old: Option<OutsideServer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let place = old.as_ref().map(|old| old.place.clone());
        let name = old.as_ref().map(|old| old.name.clone());
        let (kind, address, header) = match &place {
            Some(Place::Program { .. }) => (Kind::Program, String::new(), None),
            Some(Place::Web {
                address,
                key_header,
                ..
            }) => (Kind::Web, address.clone(), key_header.clone()),
            None => (Kind::Web, String::new(), None),
        };
        let line = place.as_ref().map(line_of).unwrap_or_default();
        let ending = old
            .as_ref()
            .and_then(|old| keys::server_key(old, "", cx))
            .map(|key| kept(&key));
        let name = field("比如 GitHub", name.unwrap_or_default(), window, cx);
        let address = field("https://mcp.example.com/mcp", address, window, cx);
        let header = field("Authorization", header.unwrap_or_default(), window, cx);
        let line = field(
            match cfg!(windows) {
                true => r"npx -y @modelcontextprotocol/server-filesystem@2026.7.10 D:\资料",
                false => "npx -y @modelcontextprotocol/server-filesystem@2026.7.10 /home/me/资料",
            },
            line,
            window,
            cx,
        );
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(ending.unwrap_or_else(|| "不需要就空着".into()))
        });
        let fields = [&name, &address, &key, &header, &line];
        let changed = fields.map(|field| cx.subscribe_in(field, window, Self::typed));
        let mut form = ServerForm {
            old,
            kind,
            name,
            address,
            key,
            header,
            line,
            settings: Vec::new(),
            next_setting: 0,
            wrong: None,
            pasted: None,
            trying: Trying::Not,
            _changed: changed.into(),
        };
        if let Some(Place::Program { env, keys, .. }) = place {
            for (name, value) in env {
                form.add_setting(name, value, false, window, cx);
            }
            for name in keys {
                form.add_setting(name, String::new(), true, window, cx);
            }
        }
        form
    }

    fn typed(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                // What was found out is of what was there before; what it is
                // called has nothing to do with that.
                if *field != self.name {
                    self.trying = Trying::Not;
                }
                self.wrong = None;
                self.pasted = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.ask_to_try(window, cx),
            _ => {}
        }
    }

    fn add_setting(
        &mut self,
        name: String,
        value: String,
        is_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = self
            .old
            .as_ref()
            .filter(|_| is_key)
            .and_then(|old| keys::server_key(old, &name, cx))
            .map(|key| kept(&key));
        let name = field("名字", name, window, cx);
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(is_key)
                .placeholder(kept.unwrap_or_else(|| "值".into()))
                .default_value(value)
        });
        let changed = [&name, &value].map(|field| cx.subscribe_in(field, window, Self::typed));
        self.next_setting += 1;
        self.settings.push(Setting {
            id: self.next_setting,
            name,
            value,
            is_key,
            _changed: changed,
        });
    }

    // ----- Filling it in from the clipboard ----------------------------------

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let Some(pasted) = text.as_deref().and_then(paste::read) else {
            let said = "剪贴板里没有能认出来的设置。先在它的说明里把那段 JSON 复制下来。";
            self.pasted = Some(said.into());
            return cx.notify();
        };
        let set = |field: &Entity<InputState>, text: String, window: &mut Window, cx: &mut App| {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        };
        set(&self.name, pasted.name, window, cx);
        self.settings.clear();
        match pasted.what {
            What::Web { address, key } => {
                self.kind = Kind::Web;
                let (header, key) = key.unwrap_or_default();
                set(&self.address, address, window, cx);
                set(&self.header, header.unwrap_or_default(), window, cx);
                set(&self.key, key, window, cx);
            }
            What::Program { command, env } => {
                self.kind = Kind::Program;
                set(&self.line, command, window, cx);
                for (name, value) in env {
                    let is_key = is_key_name(&name);
                    self.add_setting(name, value, is_key, window, cx);
                }
            }
        }
        self.trying = Trying::Not;
        self.wrong = None;
        self.pasted = Some(match pasted.others {
            0 => "填好了，看一遍再试连。".into(),
            others => format!("里面有 {} 个，先填了第一个。", others + 1).into(),
        });
        cx.notify();
    }

    // ----- Trying it -----------------------------------------------------------

    /// What the fields say, with the keys typed in now.
    fn read(&self, cx: &App) -> Result<Filled, Wrong> {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let key = |field: Field, typed: String| {
            let said = "这不像一个密钥：里面不能有空格、换行和中文。重新复制一次。";
            Key::parse(&typed).ok_or((field, said.into()))
        };
        match self.kind {
            Kind::Web => {
                let address = Address::parse_whole(&text(&self.address))
                    .map_err(|problem| (Field::Address, problem.said().into()))?;
                let header = Some(text(&self.header)).filter(|header| !header.is_empty());
                let header = header.filter(|it| !it.eq_ignore_ascii_case("authorization"));
                if header
                    .as_ref()
                    .is_some_and(|name| !Web::is_key_header(name))
                {
                    let said = "这个请求头不能放密钥。照它的说明填，比如 X-Api-Key。";
                    return Err((Field::Header, said.into()));
                }
                let typed = match text(&self.key) {
                    typed if typed.is_empty() => None,
                    typed => Some(key(Field::Key, typed)?),
                };
                let mut place = Place::Web {
                    address: address.as_str().to_owned(),
                    key_header: header,
                    has_key: true,
                };
                let has_key = typed.is_some() || self.kept_key(&place, "", cx).is_some();
                if let Place::Web { has_key: has, .. } = &mut place {
                    *has = has_key;
                }
                let typed = typed.map(|key| (String::new(), key));
                Ok((place, typed.into_iter().collect()))
            }
            Kind::Program => {
                let mut line = words(&self.line.read(cx).value()).into_iter();
                let command = line.next();
                let command = command.ok_or((Field::Line, "先填启动它的命令。".into()))?;
                let mut place = Place::Program {
                    command,
                    args: line.collect(),
                    env: Vec::new(),
                    keys: Vec::new(),
                };
                let (mut plain, mut names, mut typed) = (Vec::new(), Vec::new(), Vec::new());
                for setting in &self.settings {
                    let (name, value) = (text(&setting.name), text(&setting.value));
                    if name.is_empty() && value.is_empty() {
                        continue;
                    }
                    let is_name = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
                    let is_twice =
                        names.contains(&name) || plain.iter().any(|(other, _)| *other == name);
                    if name.is_empty() || !name.bytes().all(is_name) || is_twice {
                        let said =
                            "环境变量的名字只能有字母、数字和下划线，也不能重复。照它的说明填。";
                        return Err((Field::Settings, said.into()));
                    }
                    if !setting.is_key {
                        plain.push((name, value));
                        continue;
                    }
                    if !value.is_empty() {
                        typed.push((name.clone(), key(Field::Settings, value)?));
                    } else if self.kept_key(&place, &name, cx).is_none() {
                        let said = match self.has_kept(&name, cx) {
                            true => format!("命令换了，{name} 要重新填一次。"),
                            false => format!("{name} 还没有填。"),
                        };
                        return Err((Field::Settings, said.into()));
                    }
                    names.push(name);
                }
                if let Place::Program { env, keys, .. } = &mut place {
                    (*env, *keys) = (plain, names);
                }
                Ok((place, typed))
            }
        }
    }

    /// The key kept for the server as it was, if it is still that one.
    fn kept_key(&self, place: &Place, name: &str, cx: &App) -> Option<Key> {
        let old = self.old.as_ref()?;
        (old.place.bound_to() == place.bound_to())
            .then(|| keys::server_key(old, name, cx))
            .flatten()
    }

    /// Whether a key is kept for the server as it was, whatever it is now.
    fn has_kept(&self, name: &str, cx: &App) -> bool {
        let old = self.old.as_ref();
        old.is_some_and(|old| keys::server_key(old, name, cx).is_some())
    }

    /// Whether the key kept is not used any more, as it is for another
    /// address, and none is typed in.
    fn lost_key(&self, cx: &App) -> bool {
        let address = self.address.read(cx).value();
        let old = match self.old.as_ref().map(|old| &old.place) {
            Some(Place::Web { address, .. }) => address,
            _ => return false,
        };
        let is_other = Address::parse_whole(&address).is_ok_and(|now| now.as_str() != old);
        is_other && self.key.read(cx).value().is_empty() && self.has_kept("", cx)
    }

    /// 试连. A program is started only after the user says they trust it.
    fn ask_to_try(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.trying, Trying::Busy { .. }) {
            return;
        }
        let (place, typed) = match self.read(cx) {
            Ok(read) => read,
            Err(wrong) => return self.point_out(wrong, window, cx),
        };
        self.wrong = None;
        let line = line_of(&place);
        let old = self.old.as_ref();
        let is_trusted = old.is_some_and(|old| starts_the_same(&old.place, &place));
        if self.kind == Kind::Web || is_trusted {
            return self.try_it(place, typed, cx);
        }
        let this = cx.entity().downgrade();
        // What it finds in its environment can have it run something else.
        let mut started = line.clone();
        let set = set_for(&place);
        if !set.is_empty() {
            started.push_str(&format!("\n\n环境变量：{}", set.join("、")));
        }
        let (shown, _) = kernova_connect::words::visible(&started);
        let alarming = advice(&words(&line)).into_iter();
        let alarming = alarming.filter(Advice::is_alarming);
        let alarming: String = alarming.map(|it| format!("\n\n{}", it.said())).collect();
        Confirm::new("启动这个程序？", "我信得过，启动", "取消")
            .detail(format!(
                "{shown}\n\n它会以你的身份运行，能读写你电脑上的文件，也能联网，Kernova 管不住它。只启动你信得过的。{alarming}"
            ))
            .dangerous()
            .ask(window, cx, move |_, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.try_it(place.clone(), typed.clone(), cx);
                });
            });
    }

    fn point_out(&mut self, wrong: Wrong, window: &mut Window, cx: &mut Context<Self>) {
        let field = match wrong.0 {
            Field::Name => Some(&self.name),
            Field::Address => Some(&self.address),
            Field::Key => Some(&self.key),
            Field::Header => Some(&self.header),
            Field::Line => Some(&self.line),
            Field::Settings => None,
        };
        if let Some(field) = field {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
        self.wrong = Some(wrong);
        cx.notify();
    }

    fn try_it(&mut self, place: Place, typed: Vec<(String, Key)>, cx: &mut Context<Self>) {
        let key = |name: &str| {
            let mut typed = typed.iter();
            let typed = typed.find(|(of, _)| of == name).map(|(_, key)| key.clone());
            typed.or_else(|| self.kept_key(&place, name, cx))
        };
        let Some(server) = place.server(key) else {
            return;
        };
        let connecting = connect(server);
        let task = cx.spawn(async move |this, cx| {
            let connected = connecting.done().await;
            let _ = this.update(cx, |this, cx| this.tried(connected, cx));
        });
        self.trying = Trying::Busy { _task: task };
        cx.notify();
    }

    /// What came of it. The connection is let go of, and so is a program
    /// that was started for it.
    fn tried(&mut self, connected: Result<Connected, Problem>, cx: &mut Context<Self>) {
        cx.notify();
        let connected = match connected {
            Ok(connected) => connected,
            Err(problem) => {
                self.trying = Trying::Failed(problem);
                return;
            }
        };
        let old = self.old.as_ref().map_or(&[][..], |old| &old.tools);
        let listed = |tool: &Tool| {
            let tool = ChosenTool::from(tool);
            let before = old.iter().find(|old| old.name == tool.name);
            let is_same = before.is_some_and(|old| old.mark == tool.mark && !old.has_changed);
            Listed {
                has_changed: before.is_some() && !is_same,
                is_chosen: match self.old {
                    Some(_) => is_same,
                    None => connected.tools.len() <= FEW && !tool.destroys,
                },
                is_open: before.is_some() && !is_same,
                tool,
            }
        };
        let tools = connected.tools.iter().map(listed).collect();
        self.trying = Trying::Found(Found {
            tools,
            left_out: connected.left_out,
        });
    }

    // ----- Keeping it ------------------------------------------------------------

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            let said = "给它起个名字，问你的时候会用到。";
            return self.point_out((Field::Name, said.into()), window, cx);
        }
        let taken = prefs::current(cx).outside().iter().any(|server| {
            server.name == name && self.old.as_ref().is_none_or(|old| old.id != server.id)
        });
        if taken {
            let said = "已经有一个叫这个名字了，换一个。";
            return self.point_out((Field::Name, said.into()), window, cx);
        }
        let (place, typed) = match self.read(cx) {
            Ok(read) => read,
            Err(wrong) => return self.point_out(wrong, window, cx),
        };
        let Trying::Found(found) = &self.trying else {
            return;
        };
        let chosen = found.tools.iter().filter(|listed| listed.is_chosen);
        let server = OutsideServer {
            id: match &self.old {
                Some(old) => old.id.clone(),
                None => new_id(),
            },
            name: kernova_connect::words::clean(&name),
            is_off: self.old.as_ref().is_some_and(|old| old.is_off),
            place,
            tools: chosen.map(|listed| listed.tool.clone()).collect(),
        };
        // Those that are not its own any more are taken out of the store,
        // and those it still has are kept for what it is now.
        if let Some(old) = &self.old {
            let names = server.place.key_names();
            let mut gone = old.clone();
            gone.place.retain_keys(|name| !names.contains(&name));
            keys::forget_server(&gone, cx).detach();
        }
        for (name, key) in typed {
            keys::keep_server(&server, &name, key, cx).detach();
        }
        let old = self.old.is_some();
        change(cx, |servers| match old {
            true => {
                let mut servers = servers.iter_mut();
                if let Some(kept) = servers.find(|kept| kept.id == server.id) {
                    *kept = server;
                }
            }
            false => servers.push(server),
        });
        cx.emit(Done);
    }

    #[cfg(test)]
    pub(crate) fn fields(&self) -> [Entity<InputState>; 5] {
        [
            &self.name,
            &self.address,
            &self.key,
            &self.header,
            &self.line,
        ]
        .map(Entity::clone)
    }

    #[cfg(test)]
    pub(crate) fn is_trying(&self) -> bool {
        matches!(self.trying, Trying::Busy { .. })
    }

    #[cfg(test)]
    pub(crate) fn problem(&self) -> Option<Problem> {
        match &self.trying {
            Trying::Failed(problem) => Some(problem.clone()),
            _ => None,
        }
    }
}

fn kept(key: &Key) -> SharedString {
    match key.ending() {
        Some(end) => format!("已保存（结尾是 {end}），要换就粘贴新的").into(),
        None => "已保存，要换就粘贴新的".into(),
    }
}

/// Whether the user has said that they trust this very program already.
pub(super) fn starts_the_same(old: &Place, now: &Place) -> bool {
    is_same_line(&line_of(old), &line_of(now)) && set_for(old) == set_for(now)
}

/// What a program is given in its environment, as people read it. Keys are
/// not shown.
fn set_for(place: &Place) -> Vec<String> {
    let Place::Program { env, keys, .. } = place else {
        return Vec::new();
    };
    let plain = env.iter().map(|(name, value)| format!("{name}={value}"));
    let keys = keys.iter().map(|name| format!("{name}（密钥）"));
    plain.chain(keys).collect()
}

fn new_id() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    format!("{:x}", now.map_or(0, |now| now.as_nanos()))
}

// ----- How it looks -----------------------------------------------------------------

impl ServerForm {
    /// What is wrong with a field, under it.
    fn said_under(&self, field: Field, cx: &App) -> Option<AnyElement> {
        let (_, said) = self.wrong.as_ref().filter(|(at, _)| *at == field)?;
        let said = div()
            .id("outside-wrong")
            .role(Role::Alert)
            .text_size(CAPTION)
            .line_height(relative(1.625))
            .text_color(cx.theme().danger)
            .child(said.clone())
            .aria_label(said.clone())
            .test_support();
        Some(said.into_any_element())
    }

    fn row(
        &self,
        label: &'static str,
        note: Option<&'static str>,
        input: Input,
        field: Field,
        cx: &App,
    ) -> SettingRow {
        SettingRow::new(label)
            .note_opt(note)
            .control(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(input.accessibility_label(label))
                    .children(self.said_under(field, cx)),
            )
            .stacked()
    }

    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match &self.old {
            Some(old) => old.name.clone(),
            None => "加一个外接工具".to_owned(),
        };
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                Button::new("outside-back")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowLeft)
                    .tooltip("回到外接工具")
                    .accessibility_label("回到外接工具")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Done))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .when(self.old.is_none(), |row| {
                row.child(
                    Button::new("outside-paste")
                        .outline()
                        .small()
                        .icon(IconName::ClipboardPaste)
                        .label("从剪贴板填")
                        .tooltip("把它说明里的那段 JSON 复制下来，点这里自动填好")
                        .on_click(cx.listener(|this, _, window, cx| this.paste(window, cx))),
                )
            })
    }

    fn kind_row(&self, cx: &mut Context<Self>) -> SettingRow {
        let this = cx.entity().downgrade();
        let kinds = Segmented::new("outside-kind")
            .child("网上的服务")
            .child("这台电脑上的程序")
            .selected_index(self.kind as usize)
            .on_click(move |index: &usize, _, cx| {
                let kind = [Kind::Web, Kind::Program][(*index).min(1)];
                let _ = this.update(cx, |this, cx| {
                    if this.kind != kind {
                        this.kind = kind;
                        this.trying = Trying::Not;
                        this.wrong = None;
                        cx.notify();
                    }
                });
            });
        SettingRow::new("它在哪里").control(kinds).stacked()
    }

    fn web(&self, cx: &App) -> Vec<AnyElement> {
        let key = Input::new(&self.key).mask_toggle(true);
        let lost = self.lost_key(cx).then(|| {
            let said = "地址换了，原来的密钥不会发过去。需要的话在这里重新填。";
            warning(said, cx)
        });
        let note = match keys::store_label() {
            "Windows 凭据管理器" => {
                "存在这台电脑的 Windows 凭据管理器里，只发给上面这个地址。"
            }
            "macOS 钥匙串" => "存在这台电脑的 macOS 钥匙串里，只发给上面这个地址。",
            _ => "存在这台电脑的系统密钥环里，只发给上面这个地址。",
        };
        vec![
            self.row("地址", None, Input::new(&self.address), Field::Address, cx)
                .into_any_element(),
            v_flex()
                .w_full()
                .gap_2()
                .child(self.row("密钥", Some(note), key, Field::Key, cx))
                .children(lost)
                .into_any_element(),
            self.row(
                "密钥放在哪个请求头",
                Some("一般不用改。它的说明里写了别的，再填那个名字。"),
                Input::new(&self.header),
                Field::Header,
                cx,
            )
            .into_any_element(),
        ]
    }

    fn program(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let line = words(&self.line.read(cx).value());
        let advice = advice(&line).into_iter().map(|advice| {
            let said = advice.said();
            match advice.is_alarming() {
                true => alarm(said, cx),
                false => warning(said, cx),
            }
        });
        let command = SettingRow::new("启动命令")
            .note("照它的说明填。Kernova 直接启动它，不经过命令行外壳。")
            .control(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(Input::new(&self.line).accessibility_label("启动命令"))
                    .children(self.said_under(Field::Line, cx))
                    .children(advice),
            )
            .stacked();
        vec![
            command.into_any_element(),
            self.environment(cx).into_any_element(),
        ]
    }

    fn environment(&self, cx: &mut Context<Self>) -> SettingRow {
        let rows: Vec<AnyElement> =
            self.settings
                .iter()
                .map(|setting| {
                    let id = setting.id;
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div().flex_1().min_w(rems(9.)).child(
                                Input::new(&setting.name).accessibility_label("环境变量的名字"),
                            ),
                        )
                        .child(
                            div().flex_1().min_w(rems(11.)).child(
                                Input::new(&setting.value)
                                    .accessibility_label("环境变量的值")
                                    .mask_toggle(setting.is_key),
                            ),
                        )
                        .child(
                            Checkbox::new(("outside-setting-key", id))
                                .checked(setting.is_key)
                                .label("是密钥")
                                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                                    this.set_is_key(id, *on, window, cx);
                                })),
                        )
                        .child(
                            Button::new(("outside-setting-remove", id))
                                .ghost()
                                .small()
                                .icon(IconName::X)
                                .tooltip("去掉")
                                .accessibility_label("去掉这个环境变量")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.settings.retain(|setting| setting.id != id);
                                    this.trying = Trying::Not;
                                    this.wrong = None;
                                    cx.notify();
                                })),
                        )
                        .into_any_element()
                })
                .collect();
        let add = Button::new("outside-setting-add")
            .outline()
            .small()
            .icon(IconName::Plus)
            .label("加一个")
            .accessibility_label("加一个环境变量")
            .on_click(cx.listener(|this, _, window, cx| {
                this.add_setting(String::new(), String::new(), true, window, cx);
                cx.notify();
            }));
        SettingRow::new("环境变量")
            .note(format!(
                "密钥一般填在这里。勾了“是密钥”的存在{}里，只给这个程序。",
                keys::store_label()
            ))
            .control(
                v_flex()
                    .w_full()
                    .gap_2()
                    .children(rows)
                    .children(self.said_under(Field::Settings, cx))
                    .child(h_flex().child(add)),
            )
            .stacked()
    }

    fn set_is_key(&mut self, id: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.trying = Trying::Not;
        if let Some(setting) = self.settings.iter_mut().find(|setting| setting.id == id) {
            setting.is_key = on;
            setting
                .value
                .update(cx, |value, cx| value.set_masked(on, window, cx));
        }
        cx.notify();
    }

    fn try_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = matches!(self.trying, Trying::Busy { .. });
        let found = matches!(self.trying, Trying::Found(_));
        let button = Button::new("outside-try")
            .label(if found { "再试一次" } else { "试连" })
            .loading(busy)
            .on_click(cx.listener(|this, _, window, cx| this.ask_to_try(window, cx)));
        let button = match found {
            true => button.outline(),
            false => button.primary(),
        };
        let waiting = match self.kind {
            Kind::Web => "正在连接…",
            Kind::Program => "正在启动…第一次要先下载，可能得等几分钟。",
        };
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .child(button)
            .when(busy, |row| {
                row.child(
                    Button::new("outside-give-up")
                        .outline()
                        .label("算了")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.trying = Trying::Not;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_size(CAPTION)
                        .text_color(cx.theme().muted_foreground)
                        .child(waiting),
                )
            })
    }

    fn found(&self, found: &Found, cx: &mut Context<Self>) -> AnyElement {
        let chosen = found.tools.iter().filter(|listed| listed.is_chosen).count();
        let all = found.tools.len();
        let muted = cx.theme().muted_foreground;
        let title = match all {
            0 => "连上了，但是它一个工具都没有。".to_owned(),
            _ => format!("连上了。选给 AI 用的工具：{chosen} / {all}"),
        };
        let rows: Vec<AnyElement> = found
            .tools
            .iter()
            .enumerate()
            .map(|(index, listed)| self.tool(index, listed, cx))
            .collect();
        let mut left_out: Vec<String> = found
            .left_out
            .iter()
            .take(5)
            .map(|it| format!("{}（{}）", it.name, it.why))
            .collect();
        if found.left_out.len() > 5 {
            left_out.push("……".into());
        }
        let left_out = (!found.left_out.is_empty()).then(|| {
            let count = found.left_out.len();
            let said = format!("另外 {count} 个用不了：{}", left_out.join("、"));
            warning(said, cx)
        });
        let every = chosen == all;
        v_flex()
            .id("outside-found")
            .test_support()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_between()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .text_size(BODY)
                            .child(
                                Icon::new(IconName::CircleCheck)
                                    .size_4()
                                    .flex_none()
                                    .text_color(cx.theme().success),
                            )
                            .child(div().min_w_0().child(title)),
                    )
                    .when(all > 1, |row| {
                        row.child(
                            Button::new("outside-choose-all")
                                .ghost()
                                .small()
                                .label(if every { "全不选" } else { "全选" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Trying::Found(found) = &mut this.trying {
                                        for listed in &mut found.tools {
                                            listed.is_chosen = !every;
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(all > FEW && chosen == 0, |column| {
                column.child(
                    div()
                        .text_size(CAPTION)
                        .text_color(muted)
                        .child("工具很多，挑几个常用的就好：太多了 AI 反而选不准。"),
                )
            })
            .when(chosen > MAX_OFFERED, |column| {
                column.child(warning(
                    format!("一个对话最多带 {MAX_OFFERED} 个，多出来的 AI 用不到。"),
                    cx,
                ))
            })
            .when(all > 0, |column| {
                column.child(
                    v_flex()
                        .w_full()
                        .rounded(radius_lg(cx))
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(neo_look::card(cx))
                        .children(rows),
                )
            })
            .children(left_out)
            .into_any_element()
    }

    fn tool(&self, index: usize, listed: &Listed, cx: &mut Context<Self>) -> AnyElement {
        const SHORT: usize = 90;
        let muted = cx.theme().muted_foreground;
        let tool = &listed.tool;
        let description = tool.description.trim();
        let is_long = description.chars().count() > SHORT || description.contains('\n');
        let shown: SharedString = match listed.is_open || !is_long {
            true => description.to_owned().into(),
            false => {
                let line = description.replace('\n', " ");
                format!("{}…", line.chars().take(SHORT).collect::<String>()).into()
            }
        };
        let toggle = cx.listener(move |this, on: &bool, _, cx| {
            if let Trying::Found(found) = &mut this.trying
                && let Some(listed) = found.tools.get_mut(index)
            {
                listed.is_chosen = *on;
            }
            cx.notify();
        });
        h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .when(index > 0, |row| {
                row.border_t_1().border_color(cx.theme().border)
            })
            .child(
                // In the middle of the name's line.
                div().flex_none().pt(rems(0.125)).child(
                    Checkbox::new(("outside-tool", index))
                        .checked(listed.is_chosen)
                        .accessibility_label(format!("给 AI 用 {}", tool.name))
                        .on_click(toggle),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .gap_2()
                            .text_size(BODY)
                            .child(div().min_w_0().child(tool.name.clone()))
                            .when(tool.destroys, |row| {
                                row.child(Tag::danger().small().child("会删改东西"))
                            })
                            .when(listed.has_changed, |row| {
                                row.child(Tag::warning().small().child("说明改过了"))
                            }),
                    )
                    .when(!shown.is_empty(), |column| {
                        column.child(
                            div()
                                .text_size(CAPTION)
                                .line_height(relative(1.5))
                                .text_color(muted)
                                .child(shown),
                        )
                    }),
            )
            .when(is_long, |row| {
                let is_open = listed.is_open;
                row.child(
                    Button::new(("outside-tool-more", index))
                        .ghost()
                        .xsmall()
                        .icon(match is_open {
                            true => IconName::ChevronDown,
                            false => IconName::ChevronRight,
                        })
                        .accessibility_label(match is_open {
                            true => "收起说明",
                            false => "看完整的说明",
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Trying::Found(found) = &mut this.trying
                                && let Some(listed) = found.tools.get_mut(index)
                            {
                                listed.is_open = !is_open;
                            }
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }
}

impl Render for ServerForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fields = match self.kind {
            Kind::Web => self.web(cx),
            Kind::Program => self.program(cx),
        };
        let name = self.row(
            "名字",
            Some("你自己看得懂就行，问你的时候会用到。"),
            Input::new(&self.name),
            Field::Name,
            cx,
        );
        let outcome = match &self.trying {
            Trying::Failed(problem) => Some(
                InlineErrorAlert::new("outside-problem")
                    .title(problem.said())
                    .detail_opt(problem.detail.clone())
                    .into_any_element(),
            ),
            Trying::Found(found) => Some(self.found(found, cx)),
            Trying::Not | Trying::Busy { .. } => None,
        };
        let can_save = matches!(&self.trying, Trying::Found(found)
            if found.tools.iter().any(|listed| listed.is_chosen));
        let pasted = self.pasted.clone().map(|said| {
            div()
                .id("outside-pasted")
                .role(Role::Status)
                .text_size(CAPTION)
                .text_color(cx.theme().muted_foreground)
                .child(said.clone())
                .aria_label(said)
                .test_support()
        });
        v_flex()
            .id("outside-form")
            .w_full()
            .gap_5()
            .child(self.top(cx))
            .children(pasted)
            .child(self.kind_row(cx))
            .child(name)
            .children(fields)
            .child(self.try_row(cx))
            .children(outcome)
            .child(separator(cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("outside-save")
                            .primary()
                            .label("保存")
                            .disabled(!can_save)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .child(
                        Button::new("outside-cancel")
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Done))),
                    ),
            )
    }
}
