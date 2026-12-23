//! Calls of tools from outside: the user is asked, sees all that would be
//! sent and to whom, and only then is the call made. Until they allow it,
//! nothing of it leaves, and the server does not even hear of the question.

use super::{Answer, Assistant, Doing, Entry, Part};
use crate::assistant::outside::links::{self, NotCalled};
use crate::assistant::outside::seen::{Origin, Seen};
use crate::assistant::outside::{self, Offered, PREFIX, Shown, cautions};
use crate::assistant::prefs;
use gpui_kit::{App, AsyncWindowContext, Context, SharedString, WeakEntity, Window};
use kernova_ai::{ToolCall, ToolSpec};
use neo_ui::chat::ApprovalChoice;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;
use std::time::Duration;

/// How long a card is there before a press on it counts: one that was meant
/// for what was there before is none on it.
pub(super) const ARMING: Duration = Duration::from_millis(500);

const NOT_ALLOWED: &str = "The user did not allow this call, and nothing was sent. Do not call this tool again until the user writes to you. Go on without it, or say what cannot be done.";

const TURNED_OFF: &str =
    "The user has turned this tool off, and nothing was sent. Go on without it.";

const CHANGED: &str = "Nothing was sent: the server now describes this tool in another way than when the user chose it, so it is off until they have looked at it again. Go on without it, and tell the user.";

const MAYBE_DONE: &str =
    "The user stopped here, after the call was sent: it may or may not have been done.";

/// A server and a tool of it.
type Which = (String, String);

/// What a conversation has of tools from outside.
#[derive(Default)]
pub(super) struct Outside {
    /// Those the model was told of when it began.
    offered: Vec<Rc<Offered>>,
    /// The servers the user leaves out of it.
    without: BTreeSet<String>,
    /// The tools they allowed for all of it.
    allowed: HashSet<Which>,
    /// What the model was given.
    seen: Seen,
}

/// What came of tools from outside for one question.
#[derive(Default)]
pub(super) struct Calls {
    /// Those the user did not allow.
    denied: HashSet<Which>,
    /// How many were called.
    made: usize,
}

/// A call as the conversation shows it.
pub(super) struct OutsideCall {
    pub id: u64,
    /// What the service matches its result by.
    call: String,
    pub offered: Rc<Offered>,
    pub sent: Rc<Shown>,
    pub cautions: Vec<SharedString>,
    pub state: State,
}

/// How far it is.
pub(super) enum State {
    /// The user is asked.
    Asking {
        tell: async_channel::Sender<ApprovalChoice>,
        /// A press on the card counts.
        is_armed: bool,
    },
    Denied,
    /// The server is connected to, or started.
    Connecting,
    /// It has it, and is to answer.
    Sent,
    Answered {
        text: SharedString,
        is_error: bool,
    },
    /// It was not made, or no answer came, and why.
    Failed(SharedString),
    /// The user stopped it, and whether it had been sent by then.
    Stopped {
        was_sent: bool,
    },
}

impl State {
    fn is_over(&self) -> bool {
        !matches!(self, State::Asking { .. } | State::Connecting | State::Sent)
    }
}

/// A call that is to be made once the user allows it.
struct Begun {
    id: u64,
    offered: Rc<Offered>,
    arguments: Value,
    /// Gives what they choose; nothing if it is allowed already.
    chosen: Option<async_channel::Receiver<ApprovalChoice>>,
}

impl Outside {
    /// Chooses the tools for a new conversation. True if there are more than
    /// it can have.
    pub fn begin(&mut self, cx: &App) -> bool {
        self.clear();
        let prefs = prefs::current(cx);
        let (offered, more) = outside::offer(prefs.outside(), &self.without);
        self.offered = offered.into_iter().map(Rc::new).collect();
        more
    }

    /// Lets go of the conversation, but not of what the user leaves out.
    pub fn clear(&mut self) {
        *self = Outside {
            without: std::mem::take(&mut self.without),
            ..Outside::default()
        };
    }

    pub fn is_empty(&self) -> bool {
        self.offered.is_empty()
    }

    pub fn specs(&self) -> impl Iterator<Item = ToolSpec> {
        self.offered.iter().map(|offered| offered.spec())
    }

    /// Notes what the model is given of the file.
    pub fn given(&mut self, text: &str) {
        if !self.is_empty() {
            self.seen.add(Origin::File, text);
        }
    }

    pub fn is_left_out(&self, server: &str) -> bool {
        self.without.contains(server)
    }

    pub fn leave_out(&mut self, server: &str, leave_out: bool) {
        match leave_out {
            true => self.without.insert(server.to_owned()),
            false => self.without.remove(server),
        };
    }

    /// Whether the model was told of a tool of `server`.
    pub fn has(&self, server: &str) -> bool {
        self.offered.iter().any(|offered| offered.server == server)
    }
}

/// Whether a call is of a tool from outside.
pub(super) fn is_outside(call: &ToolCall) -> bool {
    call.name.starts_with(PREFIX)
}

impl Assistant {
    /// Sees a call through, from asking the user to its result. `None` once
    /// there is no conversation any more.
    pub(super) async fn call_outside(
        this: &WeakEntity<Self>,
        call: &ToolCall,
        cx: &mut AsyncWindowContext,
    ) -> Option<()> {
        let begun = this.update(cx, |this, cx| this.begin_outside(call, cx));
        let outcome = match begun.ok()? {
            Ok(begun) => Self::make(this, begun, cx).await?,
            Err(refused) => Err(refused),
        };
        this.update(cx, |this, cx| {
            this.give(call.id.clone(), outcome);
            cx.notify();
        })
        .ok()
    }

    /// Puts up the card if the user is to be asked; or says why the call is
    /// not made at all.
    fn begin_outside(&mut self, call: &ToolCall, cx: &mut Context<Self>) -> Result<Begun, String> {
        let mut offered = self.outside.offered.iter();
        let offered = offered.find(|offered| offered.called == call.name);
        let offered = offered.cloned().ok_or("There is no such tool.")?;
        let arguments = match &call.arguments {
            Ok(Value::Object(arguments)) => Value::Object(arguments.clone()),
            Ok(Value::Null) => json!({}),
            _ => return Err("The arguments have to be a JSON object.".into()),
        };
        if !self.is_still_on(&offered, cx) {
            return Err(TURNED_OFF.into());
        }
        let id = self.id();
        let noun = self.surface.noun();
        let Some(Entry::Answer(answer)) = self.entries.last_mut() else {
            return Err(NOT_ALLOWED.into());
        };
        if answer.outside.denied.contains(&offered.key()) {
            return Err(NOT_ALLOWED.into());
        }
        let cautions = cautions(
            &offered,
            &arguments,
            &self.outside.seen,
            answer.outside.made,
        );
        let asks = !cautions.is_empty() || !self.outside.allowed.contains(&offered.key());
        let prefs = prefs::current(cx);
        let name_of = |id: &str| {
            let mut servers = prefs.outside().iter();
            let server = servers.find(|server| server.id == id);
            server.map_or_else(|| "外接工具".to_owned(), |server| server.name.clone())
        };
        let (tell, chosen) = async_channel::bounded(1);
        answer.parts.push(Part::Outside(OutsideCall {
            id,
            call: call.id.clone(),
            offered: offered.clone(),
            sent: Rc::new(Shown::new(&arguments)),
            cautions: cautions
                .iter()
                .map(|caution| caution.said(noun, name_of).into())
                .collect(),
            state: match asks {
                true => State::Asking {
                    tell,
                    is_armed: false,
                },
                false => State::Connecting,
            },
        }));
        self.doing(if asks { Doing::Asking } else { Doing::Thinking }, cx);
        cx.notify();
        Ok(Begun {
            id,
            offered,
            arguments,
            chosen: asks.then_some(chosen),
        })
    }

    /// Whether the user has neither turned it off nor removed it since the
    /// conversation began.
    fn is_still_on(&self, offered: &Offered, cx: &App) -> bool {
        let prefs = prefs::current(cx);
        let mut servers = prefs.outside().iter();
        let server = servers.find(|server| server.id == offered.server);
        !self.outside.is_left_out(&offered.server)
            && server.is_some_and(|server| server.usable().any(|tool| *tool == offered.tool))
    }

    /// Waits for the user, and makes the call. Gives its result for the
    /// model.
    async fn make(
        this: &WeakEntity<Self>,
        begun: Begun,
        cx: &mut AsyncWindowContext,
    ) -> Option<Result<String, String>> {
        let Begun {
            id,
            offered,
            arguments,
            chosen,
        } = begun;
        if let Some(chosen) = chosen {
            cx.background_executor().timer(ARMING).await;
            this.update(cx, |this, cx| this.arm(id, cx)).ok()?;
            let choice = chosen.recv().await.unwrap_or(ApprovalChoice::Deny);
            let goes_on = this.update(cx, |this, cx| this.chosen(id, &offered, choice, cx));
            match goes_on.ok()? {
                Ok(()) => {}
                Err(refused) => return Some(Err(refused)),
            }
        }
        let failed = |said: SharedString, told: String| (State::Failed(said), Err(told));
        let made = match links::tool(&offered.server, &offered.tool, cx).await {
            Ok((connection, tool)) => {
                let sent = this.update(cx, |this, cx| {
                    if let Some(answer) = this.last() {
                        answer.outside.made += 1;
                    }
                    this.set_state(id, State::Sent, cx);
                    // Dropped, and with it the call, when the user stops.
                    connection.call(&tool, arguments)
                });
                match sent.ok()?.done().await {
                    Ok(answer) => {
                        let _ = this.update(cx, |this, _| {
                            let from = Origin::Server(offered.server.clone());
                            this.outside.seen.add_words(from, &answer.text);
                        });
                        let state = State::Answered {
                            text: answer.text.clone().into(),
                            is_error: answer.is_error,
                        };
                        (state, offered.answered(&answer))
                    }
                    Err(problem) => {
                        cx.update(|_, cx| links::drop_broken(&offered.server, &problem, cx))
                            .ok()?;
                        let detail = problem.detail.as_ref();
                        let detail = detail.map(|detail| format!("它的原话：{detail}"));
                        let said = format!("{}{}", problem.said(), detail.unwrap_or_default());
                        failed(said.into(), problem.told())
                    }
                }
            }
            Err(NotCalled::Gone) => failed("它已经关掉了。".into(), TURNED_OFF.into()),
            Err(NotCalled::Changed) => {
                cx.update(|_, cx| set_changed(&offered, cx)).ok()?;
                let said = "它的说明和你当初选它的时候不一样了，先停用。到设置里看一下再开。";
                failed(said.into(), CHANGED.into())
            }
            Err(NotCalled::Problem(problem)) => {
                let told = format!("Nothing was sent. {}", problem.told());
                failed(problem.said().into(), told)
            }
        };
        let (state, outcome) = made;
        this.update(cx, |this, cx| this.set_state(id, state, cx))
            .ok()?;
        Some(outcome)
    }

    /// The card has been there long enough for a press to be meant for it.
    fn arm(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(call) = self.outside_call(id)
            && let State::Asking { is_armed, .. } = &mut call.state
        {
            *is_armed = true;
            cx.notify();
        }
    }

    /// The user pressed a button of the card.
    pub(super) fn choose(
        &mut self,
        id: u64,
        choice: ApprovalChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(call) = self.outside_call(id)
            && let State::Asking {
                tell,
                is_armed: true,
            } = &call.state
        {
            let _ = tell.try_send(choice);
        }
        // The card is gone, and the focus with it.
        self.enter(window, cx);
        cx.notify();
    }

    /// Takes in what the user chose: whether the call is made.
    fn chosen(
        &mut self,
        id: u64,
        offered: &Offered,
        choice: ApprovalChoice,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let refused = match choice {
            // They may have turned it off while the card was there.
            ApprovalChoice::Once | ApprovalChoice::Conversation => {
                (!self.is_still_on(offered, cx)).then_some(TURNED_OFF)
            }
            _ => Some(NOT_ALLOWED),
        };
        if let Some(refused) = refused {
            if let Some(answer) = self.last() {
                answer.outside.denied.insert(offered.key());
            }
            self.set_state(id, State::Denied, cx);
            self.doing(Doing::Thinking, cx);
            return Err(refused.into());
        }
        // One that says it deletes things is asked about every time.
        if choice == ApprovalChoice::Conversation && !offered.tool.destroys {
            self.outside.allowed.insert(offered.key());
        }
        self.set_state(id, State::Connecting, cx);
        self.doing(Doing::Thinking, cx);
        Ok(())
    }

    fn outside_call(&mut self, id: u64) -> Option<&mut OutsideCall> {
        self.last()?.parts.iter_mut().find_map(|part| match part {
            Part::Outside(call) if call.id == id => Some(call),
            _ => None,
        })
    }

    fn set_state(&mut self, id: u64, state: State, cx: &mut Context<Self>) {
        if let Some(call) = self.outside_call(id) {
            call.state = state;
            cx.notify();
        }
    }

    /// The user stops, while a call may be under way. Gives the result of
    /// one that was sent.
    pub(super) fn stop_outside(&mut self) -> Option<(String, Result<String, String>)> {
        let calls = self.last()?.parts.iter_mut().rev();
        let mut calls = calls.filter_map(|part| match part {
            Part::Outside(call) if !call.state.is_over() => Some(call),
            _ => None,
        });
        let call = calls.next()?;
        let was_sent = matches!(call.state, State::Sent);
        call.state = State::Stopped { was_sent };
        was_sent.then(|| (call.call.clone(), Err(MAYBE_DONE.to_owned())))
    }
}

/// Turns a tool off that its server says something else of now.
fn set_changed(offered: &Offered, cx: &mut App) {
    outside::change(cx, |servers| {
        let mut servers = servers.iter_mut();
        let server = servers.find(|server| server.id == offered.server);
        let tools = server.map(|server| server.tools.iter_mut());
        for tool in tools.into_iter().flatten() {
            tool.has_changed |= tool.name == offered.tool.name;
        }
    });
}

impl Answer {
    /// Whether it waits for a call of a tool from outside, or for the user
    /// to allow one.
    pub(super) fn is_outside(&self) -> bool {
        matches!(self.parts.last(), Some(Part::Outside(call)) if !call.state.is_over())
    }
}
