//! Talking to a service over HTTPS: each request is one of its own, and its
//! answer comes as JSON or as a stream of events with the outcome in it.

use crate::problem::{Problem, ProblemKind};
use crate::protocol::{self, Era, Message, Outcome, Refusal, Speaks};
use crate::stop::Stop;
use crate::tool::header_value;
use kernova_ai::http::{self, Events};
use kernova_ai::{Address, Key};
use serde_json::Value;
use std::io::Read as _;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

/// How long a service may send nothing. Some work for minutes on a call.
const QUIET: Duration = Duration::from_secs(300);
/// The same for the questions it has the answer to at hand.
const QUIET_AT_FIRST: Duration = Duration::from_secs(30);
/// The most read of an answer, in bytes.
const MAX_BODY: u64 = 32 * 1024 * 1024;

/// A service as the user added it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Web {
    pub address: Address,
    pub key: Option<Key>,
    /// The header the key goes in; `Authorization`, after `Bearer`, without
    /// one.
    pub key_header: Option<String>,
}

/// Headers Kernova writes itself or that say who is asked, which a key
/// cannot go in.
const TAKEN: [&str; 8] = [
    "accept",
    "connection",
    "content-length",
    "content-type",
    "host",
    "origin",
    "transfer-encoding",
    "user-agent",
];

impl Web {
    /// Whether a key can go in a header of this name.
    pub fn is_key_header(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let is_token = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(is_token)
            && !name.starts_with("mcp-")
            && !TAKEN.contains(&name.as_str())
    }
}

/// A service being talked to.
pub(crate) struct Site {
    web: Web,
    /// What a service from before 2026 knows this conversation by.
    session: Mutex<Option<String>>,
}

/// What came back for a request.
struct Got {
    status: u16,
    outcome: Outcome,
}

impl Site {
    pub(crate) fn new(web: Web) -> Self {
        Site {
            web,
            session: Mutex::new(None),
        }
    }

    pub(crate) fn keys(&self) -> &[Key] {
        self.web.key.as_slice()
    }

    fn session(&self) -> Option<String> {
        let session = self.session.lock();
        session.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_session(&self, session: Option<String>) {
        let mut held = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        *held = session;
    }

    /// Finds out how the service is spoken to.
    pub(crate) fn begin(&self, stop: &Stop) -> Result<Era, Problem> {
        let first = protocol::request(&Era::Modern, 0, "server/discover", Default::default());
        let asked = self.post(&first, Some(&Era::Modern), &[], QUIET_AT_FIRST, stop);
        let speaks = match asked {
            Ok(got) => protocol::speaks(&got.outcome),
            // Older ones may well stumble over a question they do not know.
            Err(problem) if stumbled(problem.kind) => Speaks::Handshake,
            Err(problem) => return Err(problem),
        };
        match speaks {
            Speaks::Modern => Ok(Era::Modern),
            Speaks::Handshake => self.shake_hands(stop),
            Speaks::Neither => Err(ProblemKind::Version.into()),
        }
    }

    fn shake_hands(&self, stop: &Stop) -> Result<Era, Problem> {
        self.set_session(None);
        let got = self.post(&protocol::initialize(1), None, &[], QUIET_AT_FIRST, stop)?;
        let result = match got.outcome {
            Ok(result) => result,
            // Neither question is one it knows.
            Err(_) if matches!(got.status, 400 | 404 | 405 | 406 | 415) => {
                return Err(ProblemKind::NotThere.into());
            }
            Err(refusal) => return Err(self.refused(&refusal)),
        };
        let era = Era::agreed(&result)?;
        // A service that minds how it is told says so at the next request.
        let told = protocol::initialized();
        let _ = self.post(&told, Some(&era), &[], QUIET_AT_FIRST, stop);
        Ok(era)
    }

    fn refused(&self, refusal: &Refusal) -> Problem {
        Problem::from(ProblemKind::Refused).saying(&refusal.message, self.keys())
    }

    /// Asks, and gives the outcome.
    pub(crate) fn ask(
        &self,
        era: &Era,
        request: &Value,
        headers: &[(String, String)],
        stop: &Stop,
    ) -> Result<Outcome, Problem> {
        let quiet = match request["method"] == "tools/call" {
            true => QUIET,
            false => QUIET_AT_FIRST,
        };
        let had = self.session();
        let got = self.post(request, Some(era), headers, quiet, stop)?;
        // It has forgotten the conversation, and so done nothing.
        if got.status == 404 && had.is_some() {
            self.shake_hands(stop)?;
            return Ok(self.post(request, Some(era), headers, quiet, stop)?.outcome);
        }
        Ok(got.outcome)
    }

    /// Sends one message. For one that has no answer, the outcome is empty.
    fn post(
        &self,
        message: &Value,
        era: Option<&Era>,
        headers: &[(String, String)],
        quiet: Duration,
        stop: &Stop,
    ) -> Result<Got, Problem> {
        let agent = http::agent(&self.web.address, quiet);
        stop.then({
            let agent = agent.clone();
            move || agent.shutdown()
        });
        let mut request = agent
            .post(self.web.address.as_str())
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream");
        request = self.with_key(request);
        if let Some(era) = era {
            request = request.header("mcp-protocol-version", era.version());
            if *era == Era::Modern {
                let method = message["method"].as_str().unwrap_or_default();
                request = request.header("mcp-method", method);
                if let Some(name) = message["params"]["name"].as_str() {
                    request = request.header("mcp-name", header_value(name));
                }
                for (name, value) in headers {
                    request = request.header(name, value);
                }
            }
        }
        if let Some(session) = self.session() {
            request = request.header("mcp-session-id", session);
        }
        let stopped = |problem: Problem| match stop.is_stopped() {
            true => ProblemKind::Stopped.into(),
            false => problem,
        };
        let sent = request.send(message.to_string().as_bytes());
        let response = sent.map_err(|error| stopped(http::no_answer(error).into()))?;
        self.read(message, era, response, stop).map_err(stopped)
    }

    fn with_key<T>(&self, request: ureq::RequestBuilder<T>) -> ureq::RequestBuilder<T> {
        let Some(key) = &self.web.key else {
            return request;
        };
        match &self.web.key_header {
            Some(name) => request.header(name, key.expose()),
            None => request.header("authorization", format!("Bearer {}", key.expose())),
        }
    }

    fn read(
        &self,
        message: &Value,
        era: Option<&Era>,
        response: Response<Body>,
        stop: &Stop,
    ) -> Result<Got, Problem> {
        let status = response.status().as_u16();
        let header = |name: &str| {
            let value = response.headers().get(name)?;
            Some(value.to_str().ok()?.to_owned())
        };
        let is_first = message["method"] == "initialize";
        if is_first && let Some(session) = header("mcp-session-id") {
            self.set_session(Some(session));
        }
        let kind = header("content-type").unwrap_or_default().to_lowercase();
        let asks = message.get("method").and(message["id"].as_u64());
        let Some(id) = asks else {
            return match status {
                200..=299 => Ok(Got {
                    status,
                    outcome: Ok(Value::Null),
                }),
                _ => Err(self.failed(status, "")),
            };
        };
        if status == 200 && kind.starts_with("text/event-stream") {
            let outcome = self.follow(id, era, response, stop)?;
            return Ok(Got { status, outcome });
        }
        let mut body = Vec::new();
        let read = response
            .into_body()
            .into_with_config()
            .limit(MAX_BODY)
            .reader()
            .read_to_end(&mut body);
        let json: Option<Value> = serde_json::from_slice(&body).ok();
        if status != 200 {
            // Some say what is wrong the way MCP does, and others are not
            // there for it at all.
            let refusal = json.as_ref().and_then(protocol::refusal_in);
            return match (refusal, status) {
                (Some(outcome), 400..=499) if !matches!(status, 401 | 403 | 429) => Ok(Got {
                    status,
                    outcome: Err(outcome),
                }),
                (_, 400 | 404 | 405 | 406 | 415 | 422) => Ok(Got {
                    status,
                    outcome: Err(Refusal {
                        message: plain(&body),
                        ..Refusal::default()
                    }),
                }),
                (refusal, _) => {
                    let said = refusal.map_or_else(|| plain(&body), |it| it.message);
                    Err(self.failed(status, &said))
                }
            };
        }
        read.map_err(http::cut_off)?;
        let messages = protocol::messages(json.ok_or(ProblemKind::Garbled)?);
        let outcome = messages.into_iter().find_map(|message| match message {
            Message::Outcome(of, outcome) if of == id => Some(outcome),
            _ => None,
        });
        let outcome = outcome.ok_or(ProblemKind::Garbled)?;
        Ok(Got { status, outcome })
    }

    fn failed(&self, status: u16, said: &str) -> Problem {
        let kind = match status {
            300..=399 => ProblemKind::Redirected,
            401 => ProblemKind::NeedsKey,
            403 => ProblemKind::NotAllowed,
            404 | 405 => ProblemKind::NotThere,
            408 | 504 => ProblemKind::Timeout,
            429 | 500..=599 => ProblemKind::Busy,
            400..=499 => ProblemKind::Refused,
            _ => ProblemKind::Garbled,
        };
        Problem::from(kind).saying(said, self.keys())
    }

    /// Reads a stream until the outcome of a request.
    fn follow(
        &self,
        id: u64,
        era: Option<&Era>,
        response: Response<Body>,
        stop: &Stop,
    ) -> Result<Outcome, Problem> {
        let body = response.into_body().into_with_config().limit(MAX_BODY);
        let mut events = Events::new(body.reader());
        while let Some(event) = events.next_event().map_err(http::cut_off)? {
            let Ok(sent) = serde_json::from_str(&event.data) else {
                continue;
            };
            for message in protocol::messages(sent) {
                match message {
                    Message::Outcome(of, outcome) if of == id => return Ok(outcome),
                    Message::Asks { id, method } => {
                        let reply = protocol::reply_to(id, &method);
                        self.post(&reply, era, &[], QUIET_AT_FIRST, stop)?;
                    }
                    _ => {}
                }
            }
        }
        Err(ProblemKind::Cut.into())
    }

    /// Tells a service from before 2026 that the conversation is over.
    pub(crate) fn close(&self) {
        let Some(session) = self.session() else {
            return;
        };
        self.set_session(None);
        let agent = http::agent(&self.web.address, Duration::from_secs(5));
        let request = agent.delete(self.web.address.as_str());
        let _ = self
            .with_key(request)
            .header("mcp-session-id", session)
            .call();
    }
}

/// Whether what went wrong may be a service that does not know what it was
/// asked, rather than one that is not to be used.
fn stumbled(kind: ProblemKind) -> bool {
    matches!(
        kind,
        ProblemKind::Busy | ProblemKind::Cut | ProblemKind::Garbled | ProblemKind::Timeout
    )
}

/// What a body says to people; nothing of a web page.
fn plain(body: &[u8]) -> String {
    let body = String::from_utf8_lossy(body);
    match body.trim_start().starts_with(['<', '{', '[']) {
        true => String::new(),
        false => body.into_owned(),
    }
}
