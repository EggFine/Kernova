//! Asking a service over HTTPS, straight from this computer.
//!
//! Each question runs on a thread of its own and sends what comes back over
//! a channel. Letting go of the question closes its connection there and
//! then, so the service writes no more of an answer nobody reads.

use crate::conversation::{Conversation, Reply};
use crate::error::{AiError, ErrorKind};
use crate::service::{Address, Endpoint, Service};
use crate::sse::Events;
use crate::wire::{self, Ask, Piece};
use serde_json::Value;
use std::io::{self, Read};
use std::sync::Arc;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body, http};

/// How long to wait for a connection.
const CONNECT: Duration = Duration::from_secs(20);
/// How long to wait for the next byte of an answer. The services send a
/// sign of life well within it, even while a model thinks.
const QUIET: Duration = Duration::from_secs(150);
/// The same for a server of one's own, which may be loading a large model
/// and says nothing while it does.
const QUIET_CUSTOM: Duration = Duration::from_secs(900);
/// How long the service may take in nothing of what is sent.
const STUCK: Duration = Duration::from_secs(60);
/// How long a list of models may take.
const LIST: Duration = Duration::from_secs(30);

/// The most read of an error, or of a list of models.
const MAX_BODY: u64 = 4 * 1024 * 1024;

/// The most of an answer taken: several times the longest one a model gives,
/// with all that is around each word of it, but not without end.
const MAX_ANSWER: u64 = 256 * 1024 * 1024;

/// How often a question the service is too busy for is asked again.
const TRIES: u32 = 3;

/// What comes back while a question is asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// A piece of the answer.
    Piece(Piece),
    /// The service is busy; it is asked again after so many seconds.
    Waiting(u64),
    /// The whole answer. Nothing comes after it.
    Answer(Reply),
    /// There will be no answer, or no more of it. Nothing comes after it.
    Failed(AiError),
}

/// A question being asked. Drop it to stop.
pub struct Asking {
    heard: async_channel::Receiver<Heard>,
    agent: Agent,
}

impl Drop for Asking {
    fn drop(&mut self) {
        // First, for the thread to see that nobody listens, and that the
        // connection was not merely lost.
        self.heard.close();
        self.agent.clone().shutdown();
    }
}

impl Asking {
    /// What comes next; `None` once nothing does.
    pub async fn next(&self) -> Option<Heard> {
        self.heard.recv().await.ok()
    }

    /// The same, for code that may wait.
    pub fn next_blocking(&self) -> Option<Heard> {
        self.heard.recv_blocking().ok()
    }
}

/// A model a service has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    /// The name it is asked by.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// The longest answer it gives, in tokens, where the service says.
    pub longest: Option<u64>,
}

/// What asking for the models found.
#[derive(Clone, Debug, PartialEq)]
pub struct Models {
    pub models: Vec<Model>,
    /// The address that answered: the one given, or, for a bare server,
    /// that with `/v1` after it.
    pub address: Address,
}

/// Asks `model` for the next answer of `conversation`.
pub fn ask(
    endpoint: &Endpoint,
    model: &str,
    longest: Option<u64>,
    conversation: &Conversation,
) -> Asking {
    let (tell, heard) = async_channel::unbounded();
    let agent = agent(endpoint);
    let endpoint = endpoint.clone();
    let request = wire::request(endpoint.service(), &Ask { model, longest }, conversation);
    let asked = std::thread::Builder::new()
        .name("kernova-ai".into())
        .spawn({
            let (tell, agent) = (tell.clone(), agent.clone());
            move || {
                let last = match ask_until_heard(&agent, &endpoint, &request, &tell) {
                    Ok(Some(reply)) => Heard::Answer(reply),
                    Err(error) => Heard::Failed(error),
                    // Nobody listens any more.
                    Ok(None) => return,
                };
                let _ = tell.send_blocking(last);
            }
        });
    if asked.is_err() {
        let _ = tell.try_send(Heard::Failed(ErrorKind::Offline.into()));
    }
    Asking { heard, agent }
}

type Tell = async_channel::Sender<Heard>;

/// Asks, and asks again a few times while the service is only busy and has
/// not begun to answer. `None` once nobody listens.
fn ask_until_heard(
    agent: &Agent,
    endpoint: &Endpoint,
    request: &Value,
    tell: &Tell,
) -> Result<Option<Reply>, AiError> {
    if endpoint.service().needs_key() && endpoint.key().is_none() {
        return Err(ErrorKind::NoKey.into());
    }
    let mut tries = 0;
    loop {
        tries += 1;
        let mut begun = false;
        match ask_once(agent, endpoint, request, tell, &mut begun) {
            _ if tell.is_closed() => return Ok(None),
            Err(error) if !begun && tries < TRIES && error.may_pass() => {
                let wait = error.retry_after.unwrap_or(2u64.pow(tries)).max(1);
                if tell.send_blocking(Heard::Waiting(wait)).is_err() {
                    return Ok(None);
                }
                // In short steps, to end soon after nobody listens.
                for _ in 0..wait * 4 {
                    std::thread::sleep(Duration::from_millis(250));
                    if tell.is_closed() {
                        return Ok(None);
                    }
                }
            }
            result => return result,
        }
    }
}

fn ask_once(
    agent: &Agent,
    endpoint: &Endpoint,
    request: &Value,
    tell: &Tell,
    begun: &mut bool,
) -> Result<Option<Reply>, AiError> {
    let service = endpoint.service();
    let body = serde_json::to_vec(request).map_err(|_| AiError::from(ErrorKind::BadRequest))?;
    let request = with_headers(agent.post(endpoint.url(wire::path(service))), endpoint)
        .header("content-type", "application/json")
        .header("accept", "text/event-stream");
    let response = request.send(&body[..]).map_err(no_answer)?;
    let response = check(response, endpoint)?;

    let mut decoder = wire::decoder(service);
    let mut events = Events::new(
        response
            .into_body()
            .into_with_config()
            .limit(MAX_ANSWER)
            .reader(),
    );
    loop {
        // A server that hangs up without closing the connection in good
        // order has still said all it had to, if its answer is whole.
        let event = match events.next() {
            Ok(Some(event)) => event,
            Ok(None) | Err(_) if decoder.is_done() => break,
            Ok(None) if !*begun => return Err(ErrorKind::Garbled.into()),
            Ok(None) => return Err(ErrorKind::Cut.into()),
            Err(error) => return Err(cut_off(error)),
        };
        let piece = decoder.take(&event, endpoint.key())?;
        *begun = true;
        if let Some(piece) = piece
            && tell.send_blocking(Heard::Piece(piece)).is_err()
        {
            return Ok(None);
        }
    }
    Ok(Some(decoder.finish()))
}

/// The models `endpoint` has, the newest first where it says. Only the key
/// is sent. Waits for the answer, so run it off the main thread.
pub fn models(endpoint: &Endpoint) -> Result<Models, AiError> {
    if endpoint.service().needs_key() && endpoint.key().is_none() {
        return Err(ErrorKind::NoKey.into());
    }
    let error = match list(endpoint) {
        Ok(models) => {
            return Ok(Models {
                models,
                address: endpoint.address().clone(),
            });
        }
        Err(error) => error,
    };
    // `http://localhost:11434` was meant as `http://localhost:11434/v1`.
    if endpoint.service() == Service::Custom
        && matches!(error.kind, ErrorKind::NotFound | ErrorKind::Garbled)
        && let Some(address) = endpoint.address().with_v1()
        && let Ok(models) = list(&Endpoint::custom(address.clone(), endpoint.key().cloned()))
    {
        return Ok(Models { models, address });
    }
    Err(error)
}

fn list(endpoint: &Endpoint) -> Result<Vec<Model>, AiError> {
    let path = match endpoint.service() {
        Service::Claude => "/models?limit=100",
        _ => "/models",
    };
    let request = with_headers(agent(endpoint).get(endpoint.url(path)), endpoint)
        .config()
        .timeout_global(Some(LIST))
        .build();
    let response = check(request.call().map_err(no_answer)?, endpoint)?;
    let body = read_body(response.into_body()).map_err(cut_off)?;
    let json: Value =
        serde_json::from_slice(&body).map_err(|_| AiError::from(ErrorKind::Garbled))?;
    let entries = json["data"]
        .as_array()
        .ok_or_else(|| AiError::from(ErrorKind::Garbled))?;
    let mut models: Vec<(u64, Model)> = entries
        .iter()
        .filter_map(|entry| {
            let id = entry["id"].as_str().filter(|id| !id.is_empty())?;
            let model = Model {
                id: id.to_owned(),
                name: entry["display_name"].as_str().unwrap_or(id).to_owned(),
                longest: entry["max_tokens"].as_u64(),
            };
            Some((entry["created"].as_u64().unwrap_or(0), model))
        })
        .filter(|(_, model)| endpoint.service() != Service::OpenAi || answers_in_text(&model.id))
        .collect();
    // Claude gives them in order; the others say when each was made.
    models.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
    Ok(models.into_iter().map(|(_, model)| model).collect())
}

/// Whether one of OpenAI's models is one to talk with. Its list has those
/// for pictures, speech and search in it, and says nothing to tell them by
/// but their names.
fn answers_in_text(id: &str) -> bool {
    const OTHERS: [&str; 9] = [
        "audio",
        "image",
        "instruct",
        "live",
        "realtime",
        "search",
        "transcribe",
        "translate",
        "tts",
    ];
    let talks = id.starts_with("gpt-")
        || id
            .strip_prefix('o')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    talks && !OTHERS.iter().any(|other| id.contains(other))
}

/// The HTTP client for one endpoint. It checks certificates as the system
/// does, goes through the system's proxy except to a server nearby, and
/// follows no redirect, as the key would go along.
///
/// The certificates and the connection are ring's, as it is what Kernova has
/// already. rustls calls it out of date for having no post-quantum key
/// exchange; every service here agrees on the usual one.
#[allow(deprecated)]
fn agent(endpoint: &Endpoint) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let quiet = match endpoint.service() {
        Service::Custom => QUIET_CUSTOM,
        _ => QUIET,
    };
    let mut config = Agent::config_builder()
        .tls_config(tls)
        .user_agent(concat!("Kernova/", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(CONNECT))
        .timeout_per_write(Some(STUCK))
        .timeout_per_read(Some(quiet));
    if endpoint.address().is_near() {
        config = config.proxy(None);
    }
    config.build().new_agent()
}

fn with_headers<T>(
    request: ureq::RequestBuilder<T>,
    endpoint: &Endpoint,
) -> ureq::RequestBuilder<T> {
    let request = match endpoint.service() {
        Service::Claude => request.header("anthropic-version", wire::CLAUDE_VERSION),
        Service::OpenAi | Service::Custom => request,
    };
    match (endpoint.service(), endpoint.key()) {
        (_, None) => request,
        (Service::Claude, Some(key)) => request.header("x-api-key", key.expose()),
        (_, Some(key)) => request.header("authorization", format!("Bearer {}", key.expose())),
    }
}

/// The response, if it is an answer and not an error.
fn check(
    response: http::Response<Body>,
    endpoint: &Endpoint,
) -> Result<http::Response<Body>, AiError> {
    let status = response.status().as_u16();
    if status == 200 {
        return Ok(response);
    }
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|seconds| (0.0..1e9).contains(seconds))
        .map(|seconds| seconds.ceil() as u64);
    let body = read_body(response.into_body()).unwrap_or_default();
    Err(AiError::from_answer(
        status,
        retry_after,
        &body,
        endpoint.key(),
    ))
}

fn read_body(body: Body) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    body.into_with_config()
        .limit(MAX_BODY)
        .reader()
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Why there was no answer at all.
fn no_answer(error: ureq::Error) -> AiError {
    use ureq::Error;
    let kind = match error {
        Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => ErrorKind::Offline,
        Error::Timeout(_) => ErrorKind::Timeout,
        Error::Rustls(rustls::Error::InvalidCertificate(_)) | Error::Tls(_) => {
            ErrorKind::Certificate
        }
        Error::Protocol(_) | Error::LargeResponseHeader(..) => ErrorKind::Garbled,
        Error::Http(_) | Error::BadUri(_) => ErrorKind::NotFound,
        Error::Io(error) => return no_connection(&error),
        _ => ErrorKind::Offline,
    };
    kind.into()
}

/// The same for an error of the connection, which carries those of the
/// certificate inside it.
fn no_connection(error: &io::Error) -> AiError {
    let certificate = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .is_some_and(|inner| matches!(inner, rustls::Error::InvalidCertificate(_)));
    if certificate {
        ErrorKind::Certificate.into()
    } else if error.kind() == io::ErrorKind::TimedOut {
        ErrorKind::Timeout.into()
    } else {
        ErrorKind::Offline.into()
    }
}

/// Why an answer ended before its end.
fn cut_off(error: io::Error) -> AiError {
    let timed_out = error.kind() == io::ErrorKind::TimedOut
        || error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<ureq::Error>())
            .is_some_and(|inner| matches!(inner, ureq::Error::Timeout(_)));
    if timed_out {
        ErrorKind::Timeout.into()
    } else if error.kind() == io::ErrorKind::InvalidData {
        ErrorKind::Garbled.into()
    } else {
        ErrorKind::Cut.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_models_to_talk_with_are_listed() {
        for id in ["gpt-6.3-astra", "gpt-6-luna", "o3", "gpt-5.6-terra"] {
            assert!(answers_in_text(id), "{id}");
        }
        for id in [
            "gpt-4o-audio-preview",
            "gpt-image-2",
            "gpt-4o-mini-tts",
            "omni-moderation-latest",
            "text-embedding-3-large",
            "whisper-1",
        ] {
            assert!(!answers_in_text(id), "{id}");
        }
    }
}
