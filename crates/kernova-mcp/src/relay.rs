//! The local link between `kernova mcp` and the Kernova window.
//!
//! The window [`listen`]s on a local socket only the same user can reach: a
//! named pipe on Windows, and elsewhere a Unix domain socket with mode 0600
//! in the user's runtime or temporary directory. Each `kernova mcp` process
//! connects with a [`RelayClient`], says which agent it serves, then sends
//! tool calls one at a time. Messages are lines of JSON.
//!
//! Only one Kernova window listens. A second one fails to listen and runs
//! without MCP.

use interprocess::local_socket::{ListenerOptions, Name, Stream, prelude::*};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Version of the messages; both ends must use the same one.
const VERSION: u32 = 1;
/// Environment variable that replaces [`default_address`], for running
/// more than one Kernova or for tests.
pub const ADDRESS_VARIABLE: &str = "KERNOVA_MCP_ADDRESS";
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const CLOSING: &str = "Kernova closed before it answered.";

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Request {
    Hello {
        client: String,
        version: u32,
    },
    Call {
        id: u64,
        tool: String,
        #[serde(default)]
        arguments: Value,
    },
    /// The client is going away. Closing its end is not enough on Windows,
    /// where the pipe stays open while its reading thread waits.
    Bye,
}

#[derive(Serialize, Deserialize)]
struct Response {
    id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Response {
    fn answer(id: u64, answer: Result<Value, String>) -> Self {
        match answer {
            Ok(result) => Response {
                id,
                result: Some(result),
                error: None,
            },
            Err(error) => Response {
                id,
                result: None,
                error: Some(error),
            },
        }
    }
}

/// One `kernova mcp` process connected to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionId(u64);

/// What the window hears from agents.
pub enum RelayEvent {
    /// An agent connected. `client` is the name it gave MCP, such as
    /// `claude-code`; it may be empty.
    Connected {
        connection: ConnectionId,
        client: String,
    },
    /// An agent called a tool.
    Call(ToolCall),
    /// An agent went away.
    Disconnected { connection: ConnectionId },
}

/// A tool call waiting for the window's answer. The agent waits until
/// [`ToolCall::reply`] is called or the call is dropped.
pub struct ToolCall {
    connection: ConnectionId,
    tool: String,
    arguments: Value,
    reply: async_channel::Sender<Result<Value, String>>,
}

impl ToolCall {
    pub fn connection(&self) -> ConnectionId {
        self.connection
    }

    pub fn tool(&self) -> &str {
        &self.tool
    }

    pub fn arguments(&self) -> &Value {
        &self.arguments
    }

    /// Answers the call with the tool's result, or with a message telling
    /// the agent why it failed.
    pub fn reply(self, answer: Result<Value, String>) {
        let _ = self.reply.try_send(answer);
    }
}

/// The address the window listens on for the current user, unless
/// [`ADDRESS_VARIABLE`] gives another.
pub fn default_address() -> String {
    if let Some(address) = std::env::var(ADDRESS_VARIABLE)
        .ok()
        .filter(|address| !address.is_empty())
    {
        return address;
    }
    let user = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default();
    let user: String = user
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let name = if user.is_empty() {
        "kernova-mcp".to_owned()
    } else {
        format!("kernova-mcp-{user}")
    };
    if cfg!(windows) {
        name
    } else {
        let directory = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .filter(|directory| directory.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        directory
            .join(format!("{name}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Refuses a socket file at `address` that belongs to another user. In a
/// shared temporary directory anyone can make the file first and then
/// listen in on the agent's calls or answer them. A missing file passes:
/// connecting to it fails anyway.
#[cfg(unix)]
fn check_owner(address: &str) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    match std::fs::symlink_metadata(address) {
        Ok(meta) if meta.uid() != current_uid() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{address} belongs to another user, so it is not Kernova's"),
        )),
        _ => Ok(()),
    }
}

/// Named pipes on Windows are the user's own.
#[cfg(not(unix))]
fn check_owner(_address: &str) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn current_uid() -> u32 {
    // `uid_t` is a 32-bit unsigned integer on every Unix Kernova runs on.
    unsafe extern "C" {
        safe fn getuid() -> u32;
    }
    getuid()
}

fn socket_name(address: &str) -> io::Result<Name<'_>> {
    #[cfg(windows)]
    {
        address.to_ns_name::<interprocess::local_socket::GenericNamespaced>()
    }
    #[cfg(not(windows))]
    {
        address.to_fs_name::<interprocess::local_socket::GenericFilePath>()
    }
}

fn listener_options(address: &str) -> io::Result<ListenerOptions<'_>> {
    let options = ListenerOptions::new().name(socket_name(address)?);
    #[cfg(unix)]
    let options = {
        use interprocess::os::unix::local_socket::ListenerOptionsExt as _;
        options.mode(0o600)
    };
    Ok(options)
}

/// Listens at `address` on background threads and reports what agents do
/// there. Fails if another Kernova window is already listening.
pub fn listen(address: &str) -> io::Result<async_channel::Receiver<RelayEvent>> {
    let listener = match listener_options(address)?.create_sync() {
        // A socket file left behind by a Kernova that crashed refuses
        // connections and can be replaced; one that accepts them belongs to
        // a running Kernova.
        #[cfg(unix)]
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            // Another user's file at the address is not ours to replace.
            check_owner(address)?;
            if Stream::connect(socket_name(address)?).is_ok() {
                return Err(error);
            }
            listener_options(address)?
                .try_overwrite(true)
                .create_sync()?
        }
        result => result?,
    };
    let (events, receiver) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("kernova-mcp-listen".into())
        .spawn(move || accept(listener, events))?;
    Ok(receiver)
}

fn accept(
    listener: interprocess::local_socket::Listener,
    events: async_channel::Sender<RelayEvent>,
) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    for stream in listener.incoming() {
        if events.is_closed() {
            break;
        }
        let stream = match stream {
            Ok(stream) => stream,
            Err(_) => {
                // Keep a persistent failure from spinning.
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let connection = ConnectionId(NEXT.fetch_add(1, Ordering::Relaxed));
        let events = events.clone();
        let _ = std::thread::Builder::new()
            .name(format!("kernova-mcp-{}", connection.0))
            .spawn(move || serve(stream, connection, events));
    }
}

/// Answers one agent's messages until it goes away.
fn serve(stream: Stream, connection: ConnectionId, events: async_channel::Sender<RelayEvent>) {
    let mut send = &stream;
    let mut greeted = false;
    for line in BufReader::new(&stream).lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let (response, keep_going) = match serde_json::from_str::<Request>(&line) {
            Ok(Request::Bye) => break,
            Err(error) => (
                Response::answer(
                    0,
                    Err(format!("Kernova could not read the request: {error}")),
                ),
                true,
            ),
            Ok(Request::Hello { version, .. }) if version != VERSION => (
                Response::answer(
                    0,
                    Err(format!(
                        "This kernova mcp speaks relay version {version}, but the Kernova window speaks {VERSION}. Use the same Kernova program for both."
                    )),
                ),
                false,
            ),
            Ok(Request::Hello { client, .. }) => {
                let delivered = greeted
                    || events
                        .send_blocking(RelayEvent::Connected { connection, client })
                        .is_ok();
                greeted = true;
                (
                    Response::answer(0, Ok(json!({ "version": VERSION }))),
                    delivered,
                )
            }
            Ok(Request::Call { id, .. }) if !greeted => (
                Response::answer(id, Err("Say hello before calling tools.".into())),
                true,
            ),
            Ok(Request::Call {
                id,
                tool,
                arguments,
            }) => {
                let (reply, answer) = async_channel::bounded(1);
                let call = ToolCall {
                    connection,
                    tool,
                    arguments,
                    reply,
                };
                let answer = match events.send_blocking(RelayEvent::Call(call)) {
                    Ok(()) => answer
                        .recv_blocking()
                        .unwrap_or_else(|_| Err(CLOSING.into())),
                    Err(_) => Err(CLOSING.into()),
                };
                (Response::answer(id, answer), true)
            }
        };
        if write_line(&mut send, &response).is_err() || !keep_going {
            break;
        }
    }
    if greeted {
        let _ = events.send_blocking(RelayEvent::Disconnected { connection });
    }
}

fn write_line(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

/// Why [`RelayClient::call`] got no answer.
#[derive(Debug)]
pub enum CallError {
    /// The call could not be sent, so the window never received it.
    Send(io::Error),
    /// The connection broke after the call was sent; it may have been made.
    Receive(io::Error),
    /// No answer came in time; the call may still be made.
    Timeout,
}

/// A connection to the Kernova window, as `kernova mcp` holds it.
pub struct RelayClient {
    stream: Arc<Stream>,
    answers: mpsc::Receiver<io::Result<Response>>,
    next_id: u64,
}

impl RelayClient {
    /// Connects to the window listening at `address`, for the agent named
    /// `client`. Fails at once if no Kernova window is listening.
    pub fn connect(address: &str, client: &str) -> io::Result<Self> {
        check_owner(address)?;
        let stream = Arc::new(Stream::connect(socket_name(address)?)?);
        let receive = Arc::clone(&stream);
        let (sender, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("kernova-mcp-answers".into())
            .spawn(move || {
                for line in BufReader::new(&*receive).lines() {
                    let answer = line.and_then(|line| {
                        serde_json::from_str::<Response>(&line).map_err(io::Error::other)
                    });
                    let failed = answer.is_err();
                    if sender.send(answer).is_err() || failed {
                        return;
                    }
                }
                let _ = sender.send(Err(io::ErrorKind::UnexpectedEof.into()));
            })?;
        let relay = RelayClient {
            stream,
            answers,
            next_id: 1,
        };
        write_line(
            &mut &*relay.stream,
            &Request::Hello {
                client: client.to_owned(),
                version: VERSION,
            },
        )?;
        match relay.answers.recv_timeout(HELLO_TIMEOUT) {
            Ok(Ok(Response {
                error: Some(error), ..
            })) => Err(io::Error::other(error)),
            Ok(Ok(_)) => Ok(relay),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Kernova did not answer",
            )),
        }
    }

    /// Calls a tool in the window and waits up to `timeout` for its answer:
    /// the tool's result, or the message the window gave for refusing it.
    pub fn call(
        &mut self,
        tool: &str,
        arguments: &Value,
        timeout: Duration,
    ) -> Result<Result<Value, String>, CallError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = Request::Call {
            id,
            tool: tool.to_owned(),
            arguments: arguments.clone(),
        };
        write_line(&mut &*self.stream, &request).map_err(CallError::Send)?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.answers.recv_timeout(left) {
                Ok(Ok(response)) if response.id == id => {
                    return Ok(match (response.error, response.result) {
                        (Some(error), _) => Err(error),
                        (None, Some(result)) => Ok(result),
                        (None, None) => Err("Kernova gave an empty answer.".into()),
                    });
                }
                // The late answer to an earlier call that timed out.
                Ok(Ok(_)) => continue,
                Ok(Err(error)) => return Err(CallError::Receive(error)),
                Err(RecvTimeoutError::Timeout) => return Err(CallError::Timeout),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(CallError::Receive(io::ErrorKind::UnexpectedEof.into()));
                }
            }
        }
    }
}

impl Drop for RelayClient {
    fn drop(&mut self) {
        let _ = write_line(&mut &*self.stream, &Request::Bye);
    }
}

/// An address no real Kernova uses, unique to this test process and `tag`.
#[cfg(test)]
pub(crate) fn test_address(tag: &str) -> String {
    let name = format!("kernova-mcp-test-{}-{tag}", std::process::id());
    if cfg!(windows) {
        name
    } else {
        std::env::temp_dir()
            .join(format!("{name}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn another_users_socket_is_refused() {
        use std::os::unix::fs::MetadataExt as _;
        let address = test_address("owner");
        let _ = std::fs::remove_file(&address);
        let events = listen(&address).unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&address).unwrap().uid(),
            current_uid()
        );
        assert!(check_owner(&address).is_ok());
        assert!(check_owner("/no/such/kernova.sock").is_ok());
        // Only root can give the file to someone else.
        if current_uid() == 0 {
            std::os::unix::fs::lchown(&address, Some(65534), None).unwrap();
            let error = RelayClient::connect(&address, "agent").err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            // A window does not take over the address either.
            drop(events);
            let error = listen(&address).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
        let _ = std::fs::remove_file(&address);
    }

    /// Answers calls by echoing the tool name and arguments.
    fn echo_window(
        events: async_channel::Receiver<RelayEvent>,
    ) -> std::thread::JoinHandle<Vec<String>> {
        std::thread::spawn(move || {
            let mut log = Vec::new();
            while let Ok(event) = events.recv_blocking() {
                match event {
                    RelayEvent::Connected { client, .. } => log.push(format!("connected {client}")),
                    RelayEvent::Call(call) => {
                        log.push(format!("call {}", call.tool()));
                        let answer = match call.tool() {
                            "fail" => Err("refused".to_owned()),
                            tool => Ok(json!({ "tool": tool, "arguments": call.arguments() })),
                        };
                        call.reply(answer);
                    }
                    RelayEvent::Disconnected { .. } => {
                        log.push("disconnected".into());
                        break;
                    }
                }
            }
            log
        })
    }

    #[test]
    fn calls_reach_the_window_and_answers_come_back() {
        let address = test_address("echo");
        let events = listen(&address).unwrap();
        let window = echo_window(events);

        let mut relay = RelayClient::connect(&address, "test-agent").unwrap();
        let answer = relay
            .call(
                "search",
                &json!({ "query": "中文" }),
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(
            answer,
            Ok(json!({ "tool": "search", "arguments": { "query": "中文" } }))
        );
        let refused = relay
            .call("fail", &json!({}), Duration::from_secs(5))
            .unwrap();
        assert_eq!(refused, Err("refused".to_owned()));
        drop(relay);

        assert_eq!(
            window.join().unwrap(),
            [
                "connected test-agent",
                "call search",
                "call fail",
                "disconnected"
            ]
        );
    }

    #[test]
    fn only_one_window_listens() {
        let address = test_address("single");
        let _events = listen(&address).unwrap();
        assert!(listen(&address).is_err());
    }

    #[test]
    fn connecting_without_a_window_fails_at_once() {
        let address = test_address("nobody");
        let started = Instant::now();
        assert!(RelayClient::connect(&address, "agent").is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_window_that_does_not_answer_times_out() {
        let address = test_address("silent");
        let events = listen(&address).unwrap();
        // Keep calls unanswered, but alive, until the test ends.
        let held = std::thread::spawn(move || {
            let mut calls = Vec::new();
            while let Ok(event) = events.recv_blocking() {
                if let RelayEvent::Call(call) = event {
                    calls.push(call);
                }
            }
        });
        let mut relay = RelayClient::connect(&address, "agent").unwrap();
        let result = relay.call("get_document", &json!({}), Duration::from_millis(200));
        assert!(matches!(result, Err(CallError::Timeout)));
        drop(held);
    }
}
