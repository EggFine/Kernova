//! A server that is connected: the tools it has, and calling them.

use crate::pipe::{Heard, Pipe};
use crate::problem::{Problem, ProblemKind};
use crate::program::Program;
use crate::protocol::{self, Era, Outcome, Speaks};
use crate::stop::Stop;
use crate::tool::{Answer, LeftOut, Tool};
use crate::web::{Site, Web};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How long a program has to answer the first question before it is taken
/// for one that wants a handshake.
const FIRST_ANSWER: Duration = Duration::from_secs(5);
/// How long it has to begin at all: some download themselves first.
const BEGINNING: Duration = Duration::from_secs(180);
/// How long a list of tools may take.
const LISTING: Duration = Duration::from_secs(60);
/// How long a call may take. The user can stop it at any time.
const CALLING: Duration = Duration::from_secs(15 * 60);
/// The most tools taken from one server.
const MAX_TOOLS: usize = 500;

/// Where a server is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Server {
    Web(Web),
    Program(Program),
}

/// A connected server and what it has.
pub struct Connected {
    pub connection: Connection,
    pub tools: Vec<Tool>,
    pub left_out: Vec<LeftOut>,
}

/// A connection to a server. Let go of it to close it, and to end the
/// program if it is one. Copies are of the same one.
#[derive(Clone)]
pub struct Connection(Arc<Inner>);

struct Inner {
    wire: Wire,
    era: Era,
    next: AtomicU64,
}

enum Wire {
    Pipe(Pipe),
    Site(Arc<Site>),
}

/// Something that is waited for. Drop it to stop it.
pub struct Waiting<T> {
    comes: async_channel::Receiver<Result<T, Problem>>,
    stop: Stop,
}

impl<T> Drop for Waiting<T> {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

impl<T: Send + 'static> Waiting<T> {
    /// Has it done on a thread of its own.
    fn on_thread(work: impl FnOnce(&Stop) -> Result<T, Problem> + Send + 'static) -> Self {
        let (tell, comes) = async_channel::bounded(1);
        let stop = Stop::default();
        let thread = std::thread::Builder::new().name("kernova-connect".into());
        let (telling, stopping) = (tell.clone(), stop.clone());
        let started = thread.spawn(move || {
            let done = work(&stopping);
            let _ = telling.try_send(match stopping.is_stopped() {
                true => Err(ProblemKind::Stopped.into()),
                false => done,
            });
        });
        if started.is_err() {
            let _ = tell.try_send(Err(ProblemKind::NotStarted.into()));
        }
        Waiting { comes, stop }
    }

    /// Waits for it.
    pub async fn done(&self) -> Result<T, Problem> {
        let done = self.comes.recv().await;
        done.unwrap_or_else(|_| Err(ProblemKind::Stopped.into()))
    }

    /// The same, for code that may keep its thread waiting.
    pub fn done_blocking(&self) -> Result<T, Problem> {
        let done = self.comes.recv_blocking();
        done.unwrap_or_else(|_| Err(ProblemKind::Stopped.into()))
    }
}

/// Connects to a server, starting it if it is a program, and asks what
/// tools it has.
pub fn connect(server: Server) -> Waiting<Connected> {
    Waiting::on_thread(move |stop| {
        let inner = match server {
            Server::Web(web) => {
                let site = Arc::new(Site::new(web));
                Inner {
                    era: site.begin(stop)?,
                    wire: Wire::Site(site),
                    next: AtomicU64::new(2),
                }
            }
            Server::Program(program) => {
                let pipe = Pipe::start(&program)?;
                Inner {
                    era: begin(&pipe, stop)?,
                    wire: Wire::Pipe(pipe),
                    next: AtomicU64::new(2),
                }
            }
        };
        let (tools, left_out) = inner.tools(stop)?;
        Ok(Connected {
            connection: Connection(Arc::new(inner)),
            tools,
            left_out,
        })
    })
}

/// Finds out how a program is spoken to.
fn begin(pipe: &Pipe, stop: &Stop) -> Result<Era, Problem> {
    const DISCOVER: u64 = 0;
    const INITIALIZE: u64 = 1;
    let (tell, heard) = channel();
    let first = protocol::request(&Era::Modern, DISCOVER, "server/discover", Map::new());
    pipe.ask(DISCOVER, &first, &tell)?;
    let begun = Instant::now();
    let mut has_shaken = false;
    loop {
        let patience = match has_shaken {
            true => BEGINNING.saturating_sub(begun.elapsed()),
            false => FIRST_ANSWER,
        };
        match hear(&heard, patience, stop) {
            Ok((DISCOVER, outcome)) => match protocol::speaks(&outcome) {
                Speaks::Modern => return Ok(Era::Modern),
                Speaks::Neither => return Err(ProblemKind::Version.into()),
                Speaks::Handshake => {}
            },
            Ok((_, Ok(result))) => {
                let era = Era::agreed(&result)?;
                pipe.send(&protocol::initialized());
                return Ok(era);
            }
            Ok((_, Err(refused))) => {
                let problem = Problem::from(ProblemKind::Refused);
                return Err(problem.saying(&refused.message, pipe.keys()));
            }
            Err(Silent::Late) if !has_shaken => {}
            Err(Silent::Late) => return Err(ProblemKind::Timeout.into()),
            Err(Silent::Stopped) => return Err(ProblemKind::Stopped.into()),
            Err(Silent::Gone) => return Err(pipe.ended()),
        }
        if !has_shaken {
            has_shaken = true;
            pipe.ask(INITIALIZE, &protocol::initialize(INITIALIZE), &tell)?;
        }
    }
}

/// Why nothing was heard.
enum Silent {
    Late,
    Gone,
    Stopped,
}

/// Waits for an outcome, in short steps so as to end soon when stopped.
fn hear(heard: &Receiver<Heard>, patience: Duration, stop: &Stop) -> Result<Heard, Silent> {
    const STEP: Duration = Duration::from_millis(100);
    let until = Instant::now() + patience;
    loop {
        if stop.is_stopped() {
            return Err(Silent::Stopped);
        }
        let left = until.saturating_duration_since(Instant::now());
        match heard.recv_timeout(left.min(STEP)) {
            Ok(heard) => return Ok(heard),
            Err(RecvTimeoutError::Disconnected) => return Err(Silent::Gone),
            Err(RecvTimeoutError::Timeout) if left.is_zero() => return Err(Silent::Late),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

impl Inner {
    fn keys(&self) -> &[kernova_ai::Key] {
        match &self.wire {
            Wire::Pipe(pipe) => pipe.keys(),
            Wire::Site(site) => site.keys(),
        }
    }

    /// Asks, and gives the result.
    fn ask(
        &self,
        method: &str,
        params: Map<String, Value>,
        headers: &[(String, String)],
        patience: Duration,
        stop: &Stop,
    ) -> Result<Value, Problem> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let request = protocol::request(&self.era, id, method, params);
        let outcome: Outcome = match &self.wire {
            Wire::Site(site) => site.ask(&self.era, &request, headers, stop)?,
            Wire::Pipe(pipe) => {
                let (tell, heard): (Sender<Heard>, _) = channel();
                pipe.ask(id, &request, &tell)?;
                drop(tell);
                match hear(&heard, patience, stop) {
                    Ok((_, outcome)) => outcome,
                    Err(Silent::Gone) => return Err(pipe.ended()),
                    Err(silent) => {
                        pipe.forget(id);
                        return Err(match silent {
                            Silent::Stopped => ProblemKind::Stopped.into(),
                            _ => ProblemKind::Timeout.into(),
                        });
                    }
                }
            }
        };
        match outcome {
            Ok(result) => protocol::completed(result),
            Err(refusal) => {
                let refused = Problem::from(ProblemKind::Refused);
                Err(refused.saying(&refusal.message, self.keys()))
            }
        }
    }

    fn tools(&self, stop: &Stop) -> Result<(Vec<Tool>, Vec<LeftOut>), Problem> {
        let (mut tools, mut left_out) = (Vec::<Tool>::new(), Vec::new());
        let mut cursor: Option<String> = None;
        loop {
            let mut params = Map::new();
            if let Some(cursor) = &cursor {
                params.insert("cursor".into(), json!(cursor));
            }
            let result = self.ask("tools/list", params, &[], LISTING, stop)?;
            let listed = result["tools"].as_array().ok_or(ProblemKind::Garbled)?;
            for listed in listed {
                if tools.len() + left_out.len() >= MAX_TOOLS {
                    return Ok((tools, left_out));
                }
                match Tool::read(listed) {
                    Ok(tool) if tools.iter().any(|it| it.name == tool.name) => {
                        left_out.push(LeftOut {
                            name: tool.name,
                            why: "和另一个工具同名",
                        });
                    }
                    Ok(tool) => tools.push(tool),
                    Err(why) => left_out.push(why),
                }
            }
            // One that gives the same page again would never end.
            let next = result["nextCursor"].as_str().map(str::to_owned);
            if next.is_none() || next == cursor || listed.is_empty() {
                return Ok((tools, left_out));
            }
            cursor = next;
        }
    }
}

impl Connection {
    /// Calls a tool of this server's.
    pub fn call(&self, tool: &Tool, arguments: Value) -> Waiting<Answer> {
        let inner = self.0.clone();
        let headers = tool.headers.iter();
        let headers: Vec<_> = headers.filter_map(|it| it.header(&arguments)).collect();
        let mut params = Map::new();
        params.insert("name".into(), json!(tool.name));
        params.insert("arguments".into(), arguments);
        Waiting::on_thread(move |stop| {
            let result = inner.ask("tools/call", params, &headers, CALLING, stop)?;
            Ok(Answer::read(&result, inner.keys()))
        })
    }

    /// Closes it now, giving a program so long to go by itself. For when
    /// Kernova itself ends.
    pub fn close(&self, patience: Duration) {
        if let Wire::Pipe(pipe) = &self.0.wire {
            pipe.close(patience);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Wire::Site(site) = &self.wire {
            let site = site.clone();
            let thread = std::thread::Builder::new().name("kernova-connect-end".into());
            let _ = thread.spawn(move || site.close());
        }
    }
}
