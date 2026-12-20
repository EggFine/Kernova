//! `kernova mcp`: an MCP server on standard input and output, for the
//! document in the Kernova window or, without one, a headless document.
//!
//! Messages are JSON-RPC 2.0, one per line. The server answers
//! `initialize`, `ping` and `tools/list` itself. A session decides where its
//! tool calls go at its first call that finds a window or changes a
//! document, and keeps to it:
//!
//! - while a Kernova window is open, calls are relayed to it;
//! - while none is, calls go to a [`HeadlessDocument`] of the session's own,
//!   and once one of them opens, creates or edits that document, the session
//!   stays headless, so a window opening later does not take its calls;
//! - `kernova mcp --headless` works headless from the start and never looks
//!   for a window.

use crate::headless::HeadlessDocument;
use crate::relay::{self, CallError, RelayClient};
use crate::tools;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

/// MCP versions this server speaks, newest first.
const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

const INSTRUCTIONS: &str = "Kernova is a word processor. These tools read and edit one document. \
While the user has a Kernova window open, it is the document in that window: edits show there at once, the user can undo each tool call with Ctrl+Z, and the user opens and saves files. \
Without a window, the tools work headless on a document of their own: open a .kn, .docx or .md file with open_document, or start with new_document, edit it, and write it with save_document; nothing is saved until you do. \
get_document says which: its `mode` is \"window\" or \"headless\". \
Paragraphs have stable ids such as \"b12\": get them from get_document, read_paragraphs, search or get_selection, and pass them to the editing tools. \
For changes inside a paragraph prefer replace_text, which keeps its formatting; insert_paragraphs and replace_paragraph take Markdown. undo takes back the last change made through these tools.";

const NOT_RUNNING: &str = "The Kernova window this session works with has closed. Ask the user to open Kernova and the document again, then read it before editing.";
const LOST: &str = "The connection to Kernova broke before it answered, so the change may or may not have been made. Read the document to check before trying again.";
const TIMED_OUT: &str = "Kernova did not answer within 60 seconds; it may be waiting for the user in a dialog. Ask the user to check the Kernova window, and read the document before trying again.";

/// Runs `kernova mcp` until standard input closes and returns the process's
/// exit code. With `headless`, the session never looks for a window.
pub fn serve_stdio(headless: bool) -> i32 {
    let mut server = Server::new(relay::default_address());
    if headless {
        server.mode = Mode::Headless;
    }
    match server.run(io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("kernova mcp: {error}");
            1
        }
    }
}

/// Where a session's tool calls go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Not decided: each call looks for a window first.
    Undecided,
    Window,
    Headless,
}

struct Server {
    address: String,
    /// The agent's name from `initialize`.
    client: String,
    mode: Mode,
    relay: Option<RelayClient>,
    headless: HeadlessDocument,
}

impl Server {
    fn new(address: String) -> Self {
        Server {
            address,
            client: String::new(),
            mode: Mode::Undecided,
            relay: None,
            headless: HeadlessDocument::new(),
        }
    }

    /// Answers a tool call where the session's calls go, deciding that first
    /// if need be.
    fn answer(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        match self.mode {
            Mode::Window => self.relay_call(tool, arguments),
            Mode::Headless => self.headless.call(tool, arguments).0,
            Mode::Undecided => match RelayClient::connect(&self.address, &self.client) {
                Ok(relay) => {
                    self.relay = Some(relay);
                    self.mode = Mode::Window;
                    self.relay_call(tool, arguments)
                }
                Err(_) => {
                    let (answer, changed) = self.headless.call(tool, arguments);
                    if changed {
                        self.mode = Mode::Headless;
                    }
                    answer
                }
            },
        }
    }

    fn run(&mut self, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(message) => self.handle(&message),
                Err(error) => Some(error_response(
                    Value::Null,
                    -32700,
                    &format!("Parse error: {error}"),
                )),
            };
            if let Some(reply) = reply {
                let mut line = serde_json::to_vec(&reply).map_err(io::Error::other)?;
                line.push(b'\n');
                output.write_all(&line)?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// The answer to one message, or `None` for a notification.
    fn handle(&mut self, message: &Value) -> Option<Value> {
        let Some(message) = message.as_object() else {
            return Some(error_response(Value::Null, -32600, "Invalid request"));
        };
        // Without a method it is a response, and this server asks nothing.
        let method = message.get("method")?.as_str()?;
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::definitions() })),
            "tools/call" => self.call_tool(&params),
            _ => Err((-32601, format!("Method not found: {method}"))),
        };
        // Notifications, such as `notifications/initialized`, get no answer.
        let id = id?;
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error_response(id, code, &message),
        })
    }

    fn initialize(&mut self, params: &Value) -> Value {
        if let Some(name) = params["clientInfo"]["name"].as_str() {
            self.client = name.to_owned();
        }
        let requested = params["protocolVersion"].as_str().unwrap_or_default();
        let version = PROTOCOL_VERSIONS
            .into_iter()
            .find(|version| *version == requested)
            .unwrap_or(PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": "kernova",
                "title": "Kernova",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": INSTRUCTIONS,
        })
    }

    fn call_tool(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params["name"]
            .as_str()
            .ok_or((-32602, "The tool name is missing.".to_owned()))?;
        if !tools::is_tool(name) {
            return Err((-32602, format!("Unknown tool: {name}")));
        }
        let mut arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // The window may run elsewhere than the agent, so a picture is read
        // here, where its path means what the agent meant.
        // A PDF goes where the agent's path means, wherever the window runs.
        if name == "export_pdf"
            && let Some(path) = arguments.get_mut("path")
            && let Some(written) = path.as_str()
            && let Ok(absolute) = std::path::absolute(written.trim())
        {
            *path = json!(absolute.display().to_string());
        }
        if name == "insert_image"
            && let Err(message) = read_picture(&mut arguments)
        {
            return Ok(json!({
                "content": [{ "type": "text", "text": message }],
                "isError": true,
            }));
        }
        let (text, is_error) = match self.answer(name, &arguments) {
            Ok(answer) => (
                serde_json::to_string_pretty(&answer).unwrap_or_default(),
                false,
            ),
            Err(message) => (message, true),
        };
        Ok(json!({
            "content": [{ "type": "text", "text": text }],
            "isError": is_error,
        }))
    }

    /// Calls the tool in the window, connecting first if need be. A call
    /// that could not be sent never reached the window, so it is sent once
    /// more on a new connection; any other failure is reported.
    fn relay_call(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        for attempt in 0..2 {
            if self.relay.is_none() {
                match RelayClient::connect(&self.address, &self.client) {
                    Ok(relay) => self.relay = Some(relay),
                    Err(_) => return Err(NOT_RUNNING.into()),
                }
            }
            let relay = self.relay.as_mut().expect("connected above");
            let failure = match relay.call(tool, arguments, CALL_TIMEOUT) {
                Ok(answer) => return answer,
                Err(failure) => failure,
            };
            self.relay = None;
            match failure {
                CallError::Send(_) if attempt == 0 => continue,
                CallError::Send(_) => return Err(NOT_RUNNING.into()),
                CallError::Receive(_) => return Err(LOST.into()),
                CallError::Timeout => return Err(TIMED_OUT.into()),
            }
        }
        Err(NOT_RUNNING.into())
    }
}

/// Replaces an `insert_image` call's `path` with the file's bytes.
fn read_picture(arguments: &mut Value) -> Result<(), String> {
    /// Pictures larger than this are refused rather than sent on.
    const MAX_PICTURE: u64 = 64 * 1024 * 1024;
    let Some(arguments) = arguments.as_object_mut() else {
        return Ok(());
    };
    let Some(path) = arguments.remove("path") else {
        return Ok(());
    };
    let path = path.as_str().ok_or("`path` must be a string.")?;
    let path = std::path::absolute(path.trim())
        .map_err(|error| format!("`{path}` is not a usable path: {error}"))?;
    let size = std::fs::metadata(&path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?
        .len();
    if size > MAX_PICTURE {
        return Err(format!(
            "{} is larger than 64 MB, too large to insert.",
            path.display()
        ));
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    arguments.insert(
        "data".into(),
        json!(kernova_document::base64::encode(&bytes)),
    );
    Ok(())
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::{RelayEvent, test_address};
    use crate::tools::{DocumentContext, Prepared, prepare};
    use kernova_document::{Document, Origin, Range};

    /// Runs the server over the given lines and returns its answers.
    fn exchange(server: &mut Server, messages: &[Value]) -> Vec<Value> {
        let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let mut output = Vec::new();
        server.run(input.as_bytes(), &mut output).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn text_of(answer: &Value) -> Value {
        serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap_or(Value::Null)
    }

    fn call(id: u64, name: &str, arguments: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": name, "arguments": arguments } })
    }

    /// A stand-in for the window: answers calls against its own document.
    fn window(events: async_channel::Receiver<RelayEvent>) -> std::thread::JoinHandle<Document> {
        std::thread::spawn(move || {
            let mut doc = kernova_markdown::import("# 标题\n\n第一段。\n").document;
            while let Ok(event) = events.recv_blocking() {
                match event {
                    RelayEvent::Call(call) => {
                        let prepared = {
                            let context = DocumentContext::new(&doc, Range::collapsed(doc.start()));
                            prepare(call.tool(), call.arguments(), &context)
                        };
                        let answer = match prepared {
                            Ok(Prepared::Read(answer)) => Ok(answer),
                            Ok(Prepared::Edit(edit)) => doc
                                .edit(Origin::Mcp, |tx| edit.apply(tx))
                                .map(|(answer, _)| answer)
                                .map_err(|error| error.to_string()),
                            Ok(Prepared::Undo) => Err("Nothing to undo here.".into()),
                            Ok(Prepared::ExportPdf { .. }) => Err("No PDF here.".into()),
                            Err(error) => Err(error.message().to_owned()),
                        };
                        call.reply(answer);
                    }
                    RelayEvent::Disconnected { .. } => break,
                    RelayEvent::Connected { .. } => {}
                }
            }
            doc
        })
    }

    #[test]
    fn handshake_and_tool_list_work_without_a_window() {
        let mut server = Server::new(test_address("handshake"));
        let answers = exchange(
            &mut server,
            &[
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "claude-code", "version": "2.1" },
                } }),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
                json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
                json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/list" }),
                call(5, "get_document", json!({})),
                call(6, "no_such_tool", json!({})),
            ],
        );
        assert_eq!(answers.len(), 6, "the notification gets no answer");
        assert_eq!(answers[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(answers[0]["result"]["serverInfo"]["name"], "kernova");
        assert_eq!(server.client, "claude-code");
        assert_eq!(
            answers[1]["result"]["tools"].as_array().unwrap().len(),
            tools::definitions().len()
        );
        assert_eq!(answers[2]["result"], json!({}));
        assert_eq!(answers[3]["error"]["code"], -32601);
        // Without a window, the document is the session's own.
        assert_eq!(answers[4]["result"]["isError"], false);
        let overview = text_of(&answers[4]);
        assert_eq!(overview["mode"], "headless");
        // A read does not settle where the session works.
        assert_eq!(server.mode, Mode::Undecided);
        assert_eq!(answers[5]["error"]["code"], -32602);
    }

    #[test]
    fn unknown_protocol_versions_get_the_newest() {
        let mut server = Server::new(test_address("version"));
        let answers = exchange(
            &mut server,
            &[json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                      "params": { "protocolVersion": "2099-01-01" } })],
        );
        assert_eq!(
            answers[0]["result"]["protocolVersion"],
            PROTOCOL_VERSIONS[0]
        );
    }

    #[test]
    fn tool_calls_are_answered_by_the_window() {
        let address = test_address("calls");
        let window = window(relay::listen(&address).unwrap());
        let mut server = Server::new(address);
        let answers = exchange(
            &mut server,
            &[
                call(
                    1,
                    "replace_text",
                    json!({ "find": "第一段", "replace": "第一部分" }),
                ),
                call(2, "read_paragraphs", json!({})),
                call(
                    3,
                    "replace_text",
                    json!({ "find": "没有的", "replace": "x" }),
                ),
            ],
        );
        assert_eq!(answers[0]["result"]["isError"], false);
        let read: Value =
            serde_json::from_str(answers[1]["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(read["paragraphs"][1]["text"], "第一部分。");
        assert_eq!(answers[2]["result"]["isError"], true);
        drop(server);
        assert_eq!(window.join().unwrap().plain_text(), "标题\n第一部分。");
    }

    #[test]
    fn a_session_that_edits_headless_stays_headless() {
        let address = test_address("stays-headless");
        let mut server = Server::new(address.clone());
        exchange(
            &mut server,
            &[call(
                1,
                "insert_paragraphs",
                json!({ "markdown": "无头写的" }),
            )],
        );
        assert_eq!(server.mode, Mode::Headless);
        // A window opening later does not take the session's calls.
        let _events = relay::listen(&address).unwrap();
        let answers = exchange(&mut server, &[call(2, "get_document", json!({}))]);
        let overview = text_of(&answers[0]);
        assert_eq!(overview["mode"], "headless");
        assert_eq!(overview["characters"], 4);
    }

    #[test]
    fn a_headless_session_never_looks_for_the_window() {
        let address = test_address("forced-headless");
        let window = window(relay::listen(&address).unwrap());
        let mut server = Server::new(address);
        server.mode = Mode::Headless;
        let answers = exchange(&mut server, &[call(1, "get_document", json!({}))]);
        assert_eq!(text_of(&answers[0])["mode"], "headless");
        drop(server);
        drop(window);
    }

    #[test]
    fn file_tools_are_refused_in_the_window() {
        let address = test_address("window-files");
        let window = window(relay::listen(&address).unwrap());
        let mut server = Server::new(address);
        let answers = exchange(
            &mut server,
            &[
                call(1, "get_document", json!({})),
                call(2, "save_document", json!({ "path": "x.docx" })),
            ],
        );
        assert_eq!(server.mode, Mode::Window);
        assert_eq!(text_of(&answers[0])["mode"], "window");
        assert_eq!(answers[1]["result"]["isError"], true);
        drop(server);
        window.join().unwrap();
    }
}
