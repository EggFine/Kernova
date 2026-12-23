//! The servers Kernova is connected to now. One is connected to, or started
//! if it is a program, when the user first lets a tool of it be called, and
//! stays connected for all windows until Kernova ends, or until it is
//! turned off, changed or removed.

use super::server::{ChosenTool, OutsideServer};
use crate::assistant::{keys, prefs};
use gpui_kit::{App, AsyncApp, BorrowAppContext as _, Global};
use kernova_connect::{Connected, Connection, Problem, ProblemKind, Server, Tool, connect};
use std::collections::HashMap;
use std::time::Duration;

/// How long programs have to end by themselves when Kernova does.
const GOODBYE: Duration = Duration::from_millis(60);

/// How long it waits before it looks again whether the keys are read.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// One connected to, as it was then.
struct Link {
    server: Server,
    connection: Connection,
    tools: Vec<Tool>,
}

/// Those connected to, by their ids.
#[derive(Default)]
pub(crate) struct Links(HashMap<String, Link>);

impl Global for Links {}

/// Why a call was not made.
pub(crate) enum NotCalled {
    /// The server says something else of the tool than what the user read
    /// when they chose it, or does not have it any more.
    Changed,
    /// The server was turned off or removed.
    Gone,
    Problem(Problem),
}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Links::default());
    cx.on_app_quit(|cx| {
        let links = std::mem::take(cx.global_mut::<Links>());
        cx.background_executor().spawn(async move {
            std::thread::scope(|scope| {
                for link in links.0.values() {
                    scope.spawn(|| link.connection.close(GOODBYE));
                }
            });
        })
    })
    .detach();
}

/// Lets go of what is not on any more, or is another now.
pub(crate) fn prune(cx: &mut App) {
    if !cx.has_global::<Links>() {
        return;
    }
    let servers = prefs::current(cx).outside().to_vec();
    let now: HashMap<String, Option<Server>> = servers
        .iter()
        .filter(|server| server.is_on())
        .map(|server| (server.id.clone(), at(server, cx)))
        .collect();
    cx.global_mut::<Links>()
        .0
        .retain(|id, link| now.get(id).and_then(Option::as_ref) == Some(&link.server));
}

/// Where a server is, with its keys; nothing if one of those is not there.
fn at(server: &OutsideServer, cx: &App) -> Option<Server> {
    let key = |name: &str| keys::server_key(server, name, cx);
    server.place.server(key)
}

/// Connects to a server unless it is connected already, and finds `chosen`
/// among its tools as the user read it.
pub(crate) async fn tool(
    id: &str,
    chosen: &ChosenTool,
    cx: &mut AsyncApp,
) -> Result<(Connection, Tool), NotCalled> {
    // The system may ask the user to unlock their keys first.
    cx.update(keys::read);
    while cx.update(|cx| {
        let servers = prefs::current(cx).outside().to_vec();
        let server = servers.iter().find(|server| server.id == id);
        server.is_some_and(|server| keys::reading_server(server, cx))
    }) {
        cx.background_executor().timer(LOOK_AGAIN).await;
    }
    let found = cx.update(|cx| {
        let servers = prefs::current(cx).outside().to_vec();
        let server = servers
            .iter()
            .find(|server| server.id == id && server.is_on())?;
        let server = at(server, cx).ok_or(ProblemKind::NeedsKey);
        let link = cx.try_global::<Links>()?.0.get(id);
        let link = link.filter(|link| server.as_ref() == Ok(&link.server));
        Some((server, link.map(|link| link.found(chosen))))
    });
    let (server, found) = found.ok_or(NotCalled::Gone)?;
    if let Some(found) = found {
        return found.ok_or(NotCalled::Changed);
    }
    let server = server.map_err(|kind| NotCalled::Problem(kind.into()))?;
    // Dropped, and with it the attempt, when the user stops.
    let connecting = connect(server.clone());
    let connected = connecting.done().await.map_err(NotCalled::Problem)?;
    let Connected {
        connection, tools, ..
    } = connected;
    let link = Link {
        server,
        connection,
        tools,
    };
    let found = link.found(chosen);
    cx.update(|cx| {
        if cx.has_global::<Links>() {
            cx.update_global::<Links, _>(|links, _| links.0.insert(id.to_owned(), link));
            // It may have been turned off meanwhile.
            prune(cx);
        }
    });
    found.ok_or(NotCalled::Changed)
}

/// Lets go of a server that does not answer as it should, to connect anew
/// for the next call.
pub(crate) fn drop_broken(id: &str, problem: &Problem, cx: &mut App) {
    let is_broken = matches!(
        problem.kind,
        ProblemKind::Ended
            | ProblemKind::Offline
            | ProblemKind::Cut
            | ProblemKind::Garbled
            | ProblemKind::Timeout
            | ProblemKind::NeedsKey
            | ProblemKind::NotThere
    );
    if is_broken && cx.has_global::<Links>() {
        cx.global_mut::<Links>().0.remove(id);
    }
}

impl Link {
    fn found(&self, chosen: &ChosenTool) -> Option<(Connection, Tool)> {
        let same = |tool: &&Tool| tool.name == chosen.name && tool.mark() == chosen.mark;
        let tool = self.tools.iter().find(same)?;
        Some((self.connection.clone(), tool.clone()))
    }
}
