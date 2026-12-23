//! AI tools outside Kernova, such as Claude Code and Codex, that work on the
//! files open in its windows through `kernova mcp`.
//!
//! One Kernova listens for them ([`kernova_mcp::relay`]), whatever windows
//! it has open. Each window of a file [`join`]s; a tool's call goes to the
//! window with the file it works on, or to the one the user used last when
//! it asks what is open. The user lets them in or keeps them out in 设置 →
//! AI 助手, and sees in the status bar when one is connected.

mod settings;
#[cfg(test)]
mod tests;

pub(crate) use settings::AgentSettings;

use crate::file_window::{By, FileWindow};
use crate::settings::{SettingsPage, open_settings};
use crate::state::{self, StateStore};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Anchor, AnyWindowHandle, App, AppContext as _, Context, Entity, EntityId, Global, IntoElement,
    SharedString, WeakEntity, Window,
};
use kernova_document::Origin;
use kernova_mcp::agent;
use kernova_mcp::relay::{self, ConnectionId, RelayEvent, ToolCall};
use kernova_mcp::tools::{self, File, Kind, Prepared, ToolError};
use neo_ui::{Button, DropdownMenu as _, MenuItem, Toast};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

const NOT_AN_AGENT_CHANGE: &str =
    "The last change in the Kernova window is not one an agent made, so it is the user's to undo.";
const REPLACED: &str = "The user opened another file in that Kernova window since you last read it, so what you know of it is of the old one. Read the file again before editing it.";
const CLOSED: &str = "The user closed the file you were working on. Read what is open now, with get_document, get_workbook or get_presentation, before you go on.";
const TYPING: &str =
    "The user is typing in the file just now, so nothing was changed. Try again in a moment.";
const KEPT_OUT: &str = "The user keeps AI tools out of Kernova. If they want you to work on the files open in it, ask them to switch on 让别的 AI 工具连进来 in 设置 → AI 助手. Without its windows, `kernova mcp --headless` works on files by itself.";

/// Whether they may connect, in the state file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentPrefs {
    allowed: bool,
}

impl Default for AgentPrefs {
    fn default() -> Self {
        AgentPrefs { allowed: true }
    }
}

struct Hub(Entity<Agents>);

impl Global for Hub {}

/// Who is connected, and the windows they work on.
pub(crate) struct Agents {
    address: String,
    listening: Listening,
    clients: BTreeMap<ConnectionId, Client>,
    windows: Vec<Place>,
    /// Counts the times a window was turned to.
    clock: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Listening {
    /// No window of a file has been open yet.
    NotYet,
    Yes,
    /// Another Kernova is running and has them.
    Elsewhere,
    Failed(String),
}

#[derive(Default)]
struct Client {
    name: String,
    /// The file it last read or changed, of each kind.
    at: HashMap<Kind, EntityId>,
    /// The last of them.
    latest: Option<EntityId>,
    /// Which file each window held when it last read it.
    seen: HashMap<EntityId, u64>,
}

/// A window with a file.
#[derive(Clone)]
struct Place {
    id: EntityId,
    kind: Kind,
    window: AnyWindowHandle,
    desk: Rc<dyn Desk>,
    /// When the user last turned to it.
    used: u64,
    /// Counts the files opened in it, so that an edit based on what a tool
    /// read of an earlier one is refused.
    file: u64,
}

/// Listens for them once the first file is open.
pub(crate) fn init(cx: &mut App) {
    init_at(relay::default_address(), cx);
}

fn init_at(address: String, cx: &mut App) {
    let hub = cx.new(|_| Agents {
        address,
        listening: Listening::NotYet,
        clients: BTreeMap::new(),
        windows: Vec::new(),
        clock: 0,
    });
    cx.set_global(Hub(hub));
}

fn hub(cx: &App) -> Option<Entity<Agents>> {
    cx.try_global::<Hub>().map(|hub| hub.0.clone())
}

fn allowed(cx: &App) -> bool {
    cx.try_global::<StateStore>()
        .is_none_or(|store| store.state().agents.allowed)
}

fn allow(allowed: bool, cx: &mut App) {
    state::update(cx, |state| state.agents.allowed = allowed);
    if let Some(hub) = hub(cx) {
        hub.update(cx, |_, cx| cx.notify());
        listen(&hub, cx);
    }
}

/// Lets AI tools work on a window's file, for as long as it is open.
pub(crate) fn join<W: FileWindow>(window: &mut Window, cx: &mut Context<W>) {
    let Some(hub) = hub(cx) else {
        return;
    };
    let (id, handle) = (cx.entity_id(), window.window_handle());
    let desk = Rc::new(cx.weak_entity());
    hub.update(cx, |hub, _| {
        hub.clock += 1;
        hub.windows.push(Place {
            id,
            kind: W::File::KIND,
            window: handle,
            desk,
            used: hub.clock,
            file: 0,
        });
    });
    listen(&hub, cx);
    // The status bar shows who is connected.
    cx.observe(&hub, |_, _, cx| cx.notify()).detach();
    let turned_to = hub.downgrade();
    cx.observe_window_activation(window, move |_, window, cx| {
        if window.is_window_active()
            && let Some(hub) = turned_to.upgrade()
        {
            hub.update(cx, |hub, _| hub.turned_to(id));
            // The other Kernova may have closed since.
            listen(&hub, cx);
        }
    })
    .detach();
    let gone = hub.downgrade();
    cx.on_release(move |_, cx| {
        let _ = gone.update(cx, |hub, _| hub.windows.retain(|place| place.id != id));
    })
    .detach();
}

/// Another file took the place of the one open in a window.
pub(crate) fn file_replaced<W: FileWindow>(cx: &mut Context<W>) {
    let id = cx.entity_id();
    if let Some(hub) = hub(cx) {
        hub.update(cx, |hub, _| {
            let mut places = hub.windows.iter_mut();
            if let Some(place) = places.find(|place| place.id == id) {
                place.file += 1;
            }
        });
    }
}

/// Listens, unless it does already or another Kernova still has them.
fn listen(hub: &Entity<Agents>, cx: &mut App) {
    let shown = hub.read(cx);
    if shown.listening == Listening::Yes || shown.windows.is_empty() {
        return;
    }
    let events = relay::listen(&shown.address);
    let listening = match &events {
        Ok(_) => Listening::Yes,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => Listening::Elsewhere,
        // Windows says this of a pipe another program has.
        Err(error) if cfg!(windows) && error.kind() == std::io::ErrorKind::PermissionDenied => {
            Listening::Elsewhere
        }
        Err(error) => Listening::Failed(error.to_string()),
    };
    hub.update(cx, |hub, cx| {
        if hub.listening != listening {
            hub.listening = listening;
            cx.notify();
        }
    });
    let Ok(events) = events else {
        return;
    };
    let hub = hub.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(event) = events.recv().await {
            let Some(hub) = hub.upgrade() else {
                return;
            };
            cx.update(|cx| match event {
                RelayEvent::Connected { connection, client } => hub.update(cx, |hub, cx| {
                    let client = Client {
                        name: client,
                        ..Client::default()
                    };
                    hub.clients.insert(connection, client);
                    cx.notify();
                }),
                RelayEvent::Disconnected { connection } => hub.update(cx, |hub, cx| {
                    hub.clients.remove(&connection);
                    cx.notify();
                }),
                RelayEvent::Call(call) => answer(&hub, call, cx),
            });
        }
    })
    .detach();
}

/// Answers a tool's call in the window it is for.
fn answer(hub: &Entity<Agents>, call: ToolCall, cx: &mut App) {
    // They may have been switched off in another Kernova that runs too.
    let had = allowed(cx);
    if cx.has_global::<StateStore>() {
        cx.global_mut::<StateStore>().read_again();
    }
    if allowed(cx) != had {
        hub.update(cx, |_, cx| cx.notify());
    }
    if !allowed(cx) {
        return call.reply(Err(KEPT_OUT.into()));
    }
    let connection = call.connection();
    let (place, stale) = match hub.read(cx).place_for(connection, call.tool()) {
        Ok(found) => found,
        Err(refusal) => return call.reply(Err(refusal)),
    };
    let agent = hub.read(cx).signs_as(connection);
    let answered = place.window.update(cx, |_, window, cx| {
        place
            .desk
            .answer(&agent, call.tool(), call.arguments(), stale, window, cx)
    });
    let (answer, known) = answered.unwrap_or_else(|_| (Err(CLOSED.into()), false));
    if known {
        hub.update(cx, |hub, _| {
            if let Some(client) = hub.clients.get_mut(&connection) {
                client.at.insert(place.kind, place.id);
                client.latest = Some(place.id);
                client.seen.insert(place.id, place.file);
            }
        });
    }
    call.reply(answer);
}

impl Agents {
    fn turned_to(&mut self, id: EntityId) {
        self.clock += 1;
        if let Some(place) = self.windows.iter_mut().find(|place| place.id == id) {
            place.used = self.clock;
        }
    }

    /// The window a call is for, and whether another file was opened in it
    /// since the client last read it.
    fn place_for(&self, connection: ConnectionId, tool: &str) -> Result<(Place, bool), String> {
        let kinds: Vec<Kind> = Kind::ALL
            .into_iter()
            .filter(|kind| kind.has(tool))
            .collect();
        if kinds.is_empty() {
            return Err(format!("There is no tool named `{tool}`."));
        }
        let client = self.clients.get(&connection);
        let working_on = client.and_then(|client| match kinds[..] {
            [kind] => client.at.get(&kind).copied(),
            _ => client.latest,
        });
        let here = |id: EntityId| self.windows.iter().find(|place| place.id == id);
        let newest = || {
            let of_kind = self.windows.iter();
            let of_kind = of_kind.filter(|place| kinds.contains(&place.kind));
            of_kind.max_by_key(|place| place.used)
        };
        let place = match working_on {
            Some(id) if !tools::follows_the_user(tool) => match here(id) {
                None if !tools::is_read(tool) => return Err(CLOSED.into()),
                None => newest(),
                place => place,
            },
            _ => newest(),
        };
        let Some(place) = place else {
            return Err(self.nothing_open(&kinds));
        };
        let seen = client.and_then(|client| client.seen.get(&place.id));
        Ok((place.clone(), seen.is_some_and(|seen| *seen != place.file)))
    }

    fn nothing_open(&self, kinds: &[Kind]) -> String {
        let wanted = match kinds {
            [kind] => kind.noun(),
            _ => "file",
        };
        let open: Vec<String> = Kind::ALL
            .into_iter()
            .filter(|kind| self.windows.iter().any(|place| place.kind == *kind))
            .map(|kind| format!("a {} ({})", kind.noun(), kind.overview()))
            .collect();
        match open.is_empty() {
            true => format!("The user has no {wanted} open in Kernova. Ask them to open one."),
            false => format!(
                "The user has no {wanted} open in Kernova, but {}. Ask them to open one if you need it.",
                open.join(" and ")
            ),
        }
    }

    /// Whose name stays in a file beside what a client writes there.
    fn signs_as(&self, connection: ConnectionId) -> String {
        let client = self.clients.get(&connection);
        let name = client.and_then(|client| agent::known_name(&client.name));
        name.unwrap_or_else(|| agent::ASSISTANT.to_owned())
    }

    /// What to call the tools connected, in the order they came.
    fn names(&self) -> Vec<SharedString> {
        let mut names: Vec<SharedString> = Vec::new();
        for client in self.clients.values() {
            let name = product(&client.name);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }
}

/// The name people know a tool by, from the one it gives.
fn product(name: &str) -> SharedString {
    let known = agent::known_name(name);
    known.map_or("一个 AI 工具".into(), SharedString::from)
}

// ----- What a window does with a call -----------------------------------------

/// A window's file, whatever kind it is of.
trait Desk {
    /// Answers a call of the agent of that name, and says whether the client knows the file as it is
    /// now. `stale` is whether it last read another file there.
    fn answer(
        &self,
        agent: &str,
        tool: &str,
        arguments: &Value,
        stale: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> (Result<Value, String>, bool);
}

impl<W: FileWindow> Desk for WeakEntity<W> {
    fn answer(
        &self,
        agent: &str,
        tool: &str,
        arguments: &Value,
        stale: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> (Result<Value, String>, bool) {
        let Some(file) = self.upgrade() else {
            return (Err(CLOSED.into()), false);
        };
        if !tools::is_read(tool) && !file.update(cx, |file, cx| file.settle(window, cx)) {
            return (Err(TYPING.into()), false);
        }
        let open = file.read(cx).open_file(cx).agent(agent);
        let prepared = tools::prepare(tool, arguments, &open);
        let (decision, known) = decide(prepared, stale);
        let answer = decision.and_then(|prepared| match prepared {
            Prepared::Read(answer) => Ok(answer),
            Prepared::Edit(edit) => file
                .update(cx, |file, cx| {
                    file.make_edit(By::Agent(agent.to_owned()), edit, window, cx)
                })
                .map_err(|error| {
                    format!("Kernova could not make the change ({error}). Read the file again and retry.")
                }),
            Prepared::ExportPdf { path, comments } => {
                let pdf =
                    file.update(cx, |file, cx| file.pdf_with_comments(comments, window, cx))?;
                std::fs::write(&path, &pdf.bytes)
                    .map(|()| tools::pdf_exported(&path, Some(pdf.pages)))
                    .map_err(|error| format!("Could not write {}: {error}", path.display()))
            }
            // Only an agent's change: the user's own typing is theirs to
            // undo.
            Prepared::Undo => match file.read(cx).undo_origin(cx) {
                Some(Origin::Mcp) => {
                    file.update(cx, |file, cx| file.undo_last(window, cx));
                    Ok(json!({ "undone": true }))
                }
                Some(_) => Err(NOT_AN_AGENT_CHANGE.into()),
                None => Err("There is nothing to undo.".into()),
            },
        });
        (answer, known)
    }
}

/// Decides a prepared call. Returns what to do, and whether the client then
/// knows the open file: only a read, or an edit allowed against it, shows
/// that. A refused call must not, or a retry of an edit based on the earlier
/// file would go through.
fn decide<F: File>(
    prepared: Result<Prepared<F>, ToolError>,
    stale: bool,
) -> (Result<Prepared<F>, String>, bool) {
    match prepared {
        Err(error) => (Err(error.message().to_owned()), false),
        Ok(Prepared::Edit(_) | Prepared::Undo | Prepared::ExportPdf { .. }) if stale => {
            (Err(REPLACED.to_owned()), false)
        }
        // These show nothing of what the file holds.
        Ok(prepared @ (Prepared::Undo | Prepared::ExportPdf { .. })) => (Ok(prepared), false),
        Ok(prepared) => (Ok(prepared), true),
    }
}

// ----- The status bar ----------------------------------------------------------

/// Who is connected, for the status bar, with a menu to disconnect them;
/// nothing while nobody is.
pub(crate) fn status(cx: &App) -> Option<impl IntoElement + use<>> {
    let names = hub(cx)
        .filter(|_| allowed(cx))
        .map(|hub| hub.read(cx).names())?;
    let label: SharedString = match &names[..] {
        [] => return None,
        [name] => format!("{name} 已连接").into(),
        names => format!("{} 个 AI 工具已连接", names.len()).into(),
    };
    let button = Button::new("agents-connected")
        .ghost()
        .xsmall()
        .icon(gpui_kit::assets::IconName::Plug)
        .label(label)
        .tooltip("外部 AI 工具可以读写你在 Kernova 里打开的文件");
    let menu = button.dropdown_menu(move |menu, _, _| {
        // One is named on the button already.
        let menu = match &names[..] {
            [_] => menu,
            names => names
                .iter()
                .fold(menu, |menu, name| menu.label(name.clone()))
                .separator(),
        };
        menu.item(MenuItem::new("断开").on_click(|_, window, cx| disconnect(window, cx)))
            .item(MenuItem::new("设置…").on_click(|_, _, cx| {
                open_settings(Some(SettingsPage::Assistant), cx);
            }))
    });
    // Over the status bar, not over the button.
    Some(menu.anchor(Anchor::BottomRight))
}

/// Keeps them out from now on. A tool only dropped would be back with its
/// next call.
fn disconnect(window: &mut Window, cx: &mut App) {
    allow(false, cx);
    window.push_notification(
        Toast::info("以后要让它们再连进来，在 设置 → AI 助手 里打开。").title("已断开外部 AI 工具"),
        cx,
    );
}
