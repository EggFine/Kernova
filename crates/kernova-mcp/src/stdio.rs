//! `kernova mcp`: an MCP server on standard input and output, for the files
//! in Kernova's windows or, without one, headless files.
//!
//! Messages are JSON-RPC 2.0, one per line. The server speaks MCP with its
//! `initialize` handshake and, since 2026-07-28, without one: see
//! [`revision`]. It answers all but `tools/call` itself. A session decides where its
//! tool calls go at its first call that finds a window or changes a file,
//! and keeps to it:
//!
//! - while a Kernova window is open, calls are relayed to it;
//! - while none is, calls go to the session's own [`HeadlessFiles`],
//!   and once one of them opens, creates or edits a file, the session stays
//!   headless, so a window opening later does not take its calls;
//! - `kernova mcp --headless` works headless from the start and never looks
//!   for a window.

mod revision;

use crate::headless::HeadlessFiles;
use crate::relay::{self, CallError, RelayClient};
use crate::tools::{self, Kind, Reach};
use revision::{Refused, Revision};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

const CALL_TIMEOUT: Duration = Duration::from_secs(60);

const INSTRUCTIONS: &str = "Kernova is an office app for documents, workbooks and presentations. These tools read and edit the files open in its windows: edits show there at once, the user can undo each tool call with Ctrl+Z, and the user opens and saves files. \
get_document, get_workbook and get_presentation tell what the user has open of that kind, in the window they used last, and its file's name. The other tools then work on that same file, even when the user goes to another window; when they ask about another file, call the get_ tool again. \
Documents: paragraphs have stable ids such as \"b12\", from get_document, read_paragraphs, search or get_selection. For changes inside a paragraph prefer replace_text, which keeps its formatting; insert_paragraphs and replace_paragraph take Markdown. \
Workbooks: cells go by their addresses, such as \"B2:D10\"; write formulas rather than numbers you worked out. \
Presentations: slides have ids such as \"s3\" and shapes such as \"sh12\", from get_presentation and read_slides. \
undo takes back the last change made through these tools. \
Without a window, the tools work headless on files of their own, up to one document, one workbook and one presentation at a time: open one with open_document (.knd, .docx, .md, or import .doc and .pdf under a new name), open_workbook (.kns, .xlsx, .csv) or open_presentation (.knp, .pptx), or start one with new_document, new_workbook or new_presentation; edit it; and write it with save_document, save_workbook or save_presentation. Nothing is saved until you do, and export_pdf writes the one you worked on last. The get_ tools say which it is: their `mode` is \"window\" or \"headless\".";

const READ_FIRST: &str = "This session's calls now go to a Kernova window it has not read yet: the window opened after you worked without one, or the connection to Kernova was made again. So that a change does not land in a document you have not seen, read it first with get_document, get_workbook or get_presentation, then make the change.";

const NOT_RUNNING: &str = "Kernova has closed since this session began. Ask the user to open it and the file again, then read the file before editing it.";
const LOST: &str = "The connection to Kernova broke before it answered, so the change may or may not have been made. Read the file to check before trying again.";
const TIMED_OUT: &str = "Kernova did not answer within 60 seconds; it may be waiting for the user in a dialog. Ask the user to check the Kernova window, and read the file before trying again.";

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
    headless: HeadlessFiles,
    /// Whether a tool call has been answered, by the headless files or
    /// over a connection to the window.
    answered: bool,
    /// The kinds of files the calls went to that the agent has not read
    /// since: a window that opened after headless calls, or one reached over
    /// a new connection. Calls that change such a file wait for a read.
    unread: Vec<Kind>,
}

impl Server {
    fn new(address: String) -> Self {
        Server {
            address,
            client: String::new(),
            mode: Mode::Undecided,
            relay: None,
            headless: HeadlessFiles::new(),
            answered: false,
            unread: Vec::new(),
        }
    }

    /// Answers a tool call where the session's calls go, deciding that first
    /// if need be.
    fn answer(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        let answer = match self.mode {
            Mode::Window => self.relay_call(tool, arguments),
            Mode::Headless => self.headless.call(tool, arguments).0,
            Mode::Undecided => match self.connect() {
                Ok(()) => {
                    self.mode = Mode::Window;
                    self.relay_call(tool, arguments)
                }
                Err(()) => {
                    let (answer, changed) = self.headless.call(tool, arguments);
                    if changed {
                        self.mode = Mode::Headless;
                    }
                    answer
                }
            },
        };
        self.answered = true;
        answer
    }

    /// Connects to the window. After calls answered elsewhere, the window's
    /// document is one the agent has not read.
    fn connect(&mut self) -> Result<(), ()> {
        let relay = RelayClient::connect(&self.address, &self.client).map_err(|_| ())?;
        self.relay = Some(relay);
        if self.answered {
            self.unread = Kind::ALL.to_vec();
        }
        Ok(())
    }

    /// Whether the agent has read a file of a kind the tool works on.
    fn has_read_for(&self, tool: &str) -> bool {
        let mut kinds = Kind::ALL.into_iter().filter(|kind| kind.has(tool));
        kinds.any(|kind| !self.unread.contains(&kind))
    }

    fn run(&mut self, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(Value::Array(batch)) => self.handle_batch(&batch),
                Ok(message) => self.handle(&message),
                Err(error) => {
                    let refused = Refused::new(-32700, format!("Parse error: {error}"));
                    Some(error_response(Value::Null, refused))
                }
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

    /// The answers to a JSON-RPC batch, which MCP 2025-03-26 allows: one
    /// for each message that is not a notification, in an array, or `None`
    /// if all are.
    fn handle_batch(&mut self, batch: &[Value]) -> Option<Value> {
        if batch.is_empty() {
            return Some(error_response(Value::Null, invalid("Invalid request")));
        }
        let replies: Vec<Value> = batch
            .iter()
            .filter_map(|message| self.handle(message))
            .collect();
        (!replies.is_empty()).then_some(Value::Array(replies))
    }

    /// The answer to one message, or `None` for a notification.
    fn handle(&mut self, message: &Value) -> Option<Value> {
        let Some(message) = message.as_object() else {
            return Some(error_response(Value::Null, invalid("Invalid request")));
        };
        let id = message.get("id").cloned();
        let method = match message.get("method") {
            Some(Value::String(method)) => method.as_str(),
            // A response to a request; this server asks nothing.
            None if message.contains_key("result") || message.contains_key("error") => {
                return None;
            }
            _ => {
                return Some(error_response(
                    id.unwrap_or(Value::Null),
                    invalid("Invalid request: `method` must be a string."),
                ));
            }
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = self.answer_method(method, &params);
        // Notifications, such as `notifications/initialized`, get no answer.
        let id = id?;
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(refused) => error_response(id, refused),
        })
    }

    fn answer_method(&mut self, method: &str, params: &Value) -> Result<Value, Refused> {
        let revision = Revision::of(method, params)?;
        if let Some(name) = revision::client_of(params) {
            self.work_for(name);
        }
        let result = match (method, revision) {
            ("initialize", _) => self.initialize(params),
            ("ping", Revision::WithHandshake) => json!({}),
            ("server/discover", Revision::Modern) => json!({
                "supportedVersions": revision::supported(),
                "capabilities": { "tools": {} },
                "instructions": INSTRUCTIONS,
            }),
            ("tools/list", _) => json!({ "tools": tools::definitions() }),
            ("tools/call", _) => self.call_tool(params)?,
            _ => return Err(Refused::unknown_method(method)),
        };
        Ok(revision.result(method, result))
    }

    /// Takes the client's name, which its work is signed with.
    fn work_for(&mut self, name: &str) {
        name.clone_into(&mut self.client);
        self.headless.work_for(name);
    }

    fn initialize(&mut self, params: &Value) -> Value {
        if let Some(name) = params["clientInfo"]["name"].as_str() {
            self.work_for(name);
        }
        json!({
            "protocolVersion": revision::agreed(params["protocolVersion"].as_str()),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": revision::server_info(),
            "instructions": INSTRUCTIONS,
        })
    }

    fn call_tool(&mut self, params: &Value) -> Result<Value, Refused> {
        let name = params["name"]
            .as_str()
            .ok_or_else(|| Refused::new(-32602, "The tool name is missing."))?;
        if !tools::is_tool(name) {
            return Err(Refused::new(-32602, format!("Unknown tool: {name}")));
        }
        let mut arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // The window may run elsewhere than the agent, so a file is read
        // here, where its path means what the agent meant, and one to write
        // goes there too.
        let reach = tools::reach(name);
        if reach == Some(Reach::WritesFile)
            && let Some(path) = arguments.get_mut("path")
            && let Some(written) = path.as_str()
            && let Ok(absolute) = std::path::absolute(written.trim())
        {
            *path = json!(absolute.display().to_string());
        }
        if reach == Some(Reach::ReadsFile)
            && let Err(message) = read_file(&mut arguments)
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
            if self.relay.is_none() && self.connect().is_err() {
                return Err(NOT_RUNNING.into());
            }
            if changes_document(tool) && !self.has_read_for(tool) {
                return Err(READ_FIRST.into());
            }
            let relay = self.relay.as_mut().expect("connected above");
            let failure = match relay.call(tool, arguments, CALL_TIMEOUT) {
                Ok(answer) => {
                    if answer.is_ok() && tools::is_read(tool) {
                        self.unread.retain(|kind| !kind.has(tool));
                    }
                    return answer;
                }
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

/// Whether a call of `tool` in the window may change its document: every
/// tool but those that read, write a PDF, or handle files, which the window
/// refuses.
fn changes_document(tool: &str) -> bool {
    !tools::is_read(tool)
        && !matches!(
            tools::reach(tool),
            Some(Reach::WritesFile | Reach::Headless)
        )
}

/// Replaces the `path` of a call that reads a file with the file's bytes.
fn read_file(arguments: &mut Value) -> Result<(), String> {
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

fn invalid(message: &str) -> Refused {
    Refused::new(-32600, message)
}

fn error_response(id: Value, refused: Refused) -> Value {
    let mut error = json!({ "code": refused.code, "message": refused.message });
    if let Some(data) = refused.data {
        error["data"] = data;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::{RelayEvent, test_address};
    use crate::tools::{Open, Prepared, prepare};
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
                            let context = Open::new(&doc, Range::collapsed(doc.start()));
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

    /// A request that says its revision itself.
    fn modern(id: u64, method: &str, version: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientInfo": { "name": "codex", "version": "9" },
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[test]
    fn a_client_needs_no_handshake() {
        const NEW: &str = "2026-07-28";
        let mut server = Server::new(test_address("modern"));
        let read = json!({ "name": "get_document", "arguments": {} });
        let answers = exchange(
            &mut server,
            &[
                modern(1, "server/discover", NEW, json!({})),
                modern(2, "tools/list", NEW, json!({})),
                modern(3, "tools/call", NEW, read.clone()),
                modern(4, "ping", NEW, json!({})),
                modern(5, "tools/list", "2099-01-01", json!({})),
            ],
        );
        for answer in &answers[..3] {
            let result = &answer["result"];
            assert_eq!(result["resultType"], "complete");
            let server = &result["_meta"]["io.modelcontextprotocol/serverInfo"];
            assert_eq!(server["name"], "kernova");
        }
        for answer in &answers[..2] {
            assert!(answer["result"]["ttlMs"].is_u64());
            assert_eq!(answer["result"]["cacheScope"], "public");
        }
        let found = &answers[0]["result"];
        assert_eq!(found["supportedVersions"][0], NEW);
        assert_eq!(found["capabilities"], json!({ "tools": {} }));
        assert!(found["instructions"].is_string());
        assert_eq!(answers[2]["result"]["isError"], false);
        assert_eq!(server.client, "codex");
        assert_eq!(answers[3]["error"]["code"], -32601, "ping is no more");
        // Told what there is, an older client goes on with the handshake.
        let error = &answers[4]["error"];
        assert_eq!(error["code"], -32022);
        assert_eq!(error["data"]["requested"], "2099-01-01");
        assert_eq!(error["data"]["supported"][1], "2025-11-25");

        // What must be said and is not.
        let mut bare = modern(6, "tools/list", NEW, json!({}));
        let meta = bare["params"]["_meta"].as_object_mut().unwrap();
        meta.remove("io.modelcontextprotocol/clientCapabilities");
        let asked = json!({ "jsonrpc": "2.0", "id": 7, "method": "server/discover" });
        for answer in exchange(&mut server, &[bare, asked]) {
            assert_eq!(answer["error"]["code"], -32602, "{answer}");
        }

        // Both kinds of client may share a process, and one that began with
        // the handshake gets no fields it does not know.
        let old = json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/list" });
        let answers = exchange(&mut server, &[old, modern(9, "tools/call", NEW, read)]);
        let fields = answers[0]["result"].as_object().unwrap();
        assert_eq!(fields.keys().collect::<Vec<_>>(), ["tools"]);
        assert_eq!(answers[1]["result"]["resultType"], "complete");
    }

    #[test]
    fn invalid_requests_and_batches_are_answered() {
        let mut server = Server::new(test_address("invalid"));
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":5}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            r#"[{"jsonrpc":"2.0","id":3,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":"x","method":"tools/list"}]"#,
            r#"{"jsonrpc":"2.0","id":4}"#,
            r#"[]"#,
            r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#,
            r#"{"jsonrpc":"2.0","id":9,"result":{}}"#,
        ]
        .join("\n");
        let mut output = Vec::new();
        server.run(input.as_bytes(), &mut output).unwrap();
        let answers: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(answers.len(), 5, "{answers:?}");
        assert_eq!(answers[0]["id"], 1);
        assert_eq!(answers[0]["error"]["code"], -32600);
        assert_eq!(answers[1]["id"], 2);
        // A batch gets an array of answers, without the notification's.
        let batch = answers[2].as_array().unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0]["id"], 3);
        assert_eq!(batch[1]["id"], "x");
        assert!(batch[1]["result"]["tools"].is_array());
        assert_eq!(answers[3]["id"], 4);
        assert_eq!(answers[3]["error"]["code"], -32600);
        // An empty batch is invalid; one of notifications only, and a
        // response, get no answer.
        assert_eq!(answers[4]["id"], Value::Null);
        assert_eq!(answers[4]["error"]["code"], -32600);
    }

    #[test]
    fn a_window_reached_after_headless_reads_must_be_read_before_editing() {
        let address = test_address("read-first");
        let mut server = Server::new(address.clone());
        // No window yet: the agent reads its own, empty, document.
        let answers = exchange(&mut server, &[call(1, "read_paragraphs", json!({}))]);
        assert_eq!(answers[0]["result"]["isError"], false);
        assert_eq!(server.mode, Mode::Undecided);
        // The user opens Kernova with a document of their own.
        let window = window(relay::listen(&address).unwrap());
        let answers = exchange(
            &mut server,
            &[
                call(
                    2,
                    "replace_paragraph",
                    json!({ "id": "b1", "markdown": "代理写的" }),
                ),
                call(3, "undo", json!({})),
                call(4, "read_paragraphs", json!({})),
                call(
                    5,
                    "replace_paragraph",
                    json!({ "id": "b1", "markdown": "代理写的" }),
                ),
            ],
        );
        for refused in &answers[..2] {
            assert_eq!(refused["result"]["isError"], true);
            assert_eq!(refused["result"]["content"][0]["text"], READ_FIRST);
        }
        assert_eq!(text_of(&answers[2])["paragraphs"][0]["text"], "标题");
        assert_eq!(answers[3]["result"]["isError"], false);
        drop(server);
        assert_eq!(window.join().unwrap().plain_text(), "代理写的\n第一段。");
    }

    #[test]
    fn a_new_connection_to_the_window_must_be_read_before_editing() {
        let address = test_address("reconnect");
        // A window that answers four calls, over however many connections.
        let events = relay::listen(&address).unwrap();
        let window = std::thread::spawn(move || {
            let mut doc = kernova_markdown::import("# 标题\n\n第一段。\n").document;
            let mut calls = 0;
            while calls < 4
                && let Ok(event) = events.recv_blocking()
            {
                let RelayEvent::Call(call) = event else {
                    continue;
                };
                calls += 1;
                let prepared = {
                    let context = Open::new(&doc, Range::collapsed(doc.start()));
                    prepare(call.tool(), call.arguments(), &context)
                };
                let answer = match prepared {
                    Ok(Prepared::Read(answer)) => Ok(answer),
                    Ok(Prepared::Edit(edit)) => doc
                        .edit(Origin::Mcp, |tx| edit.apply(tx))
                        .map(|(answer, _)| answer)
                        .map_err(|error| error.to_string()),
                    _ => Err("Not here.".into()),
                };
                call.reply(answer);
            }
            doc
        });
        let mut server = Server::new(address.clone());
        let answers = exchange(
            &mut server,
            &[
                call(1, "read_paragraphs", json!({})),
                call(
                    2,
                    "replace_text",
                    json!({ "find": "第一段", "replace": "一" }),
                ),
            ],
        );
        assert_eq!(answers[1]["result"]["isError"], false);
        assert!(server.unread.is_empty());
        // The connection breaks; the next call makes a new one, which may
        // reach a window that opened another document meanwhile.
        server.relay = None;
        let answers = exchange(
            &mut server,
            &[
                call(3, "replace_text", json!({ "find": "一", "replace": "二" })),
                call(4, "get_document", json!({})),
                call(5, "replace_text", json!({ "find": "一", "replace": "二" })),
            ],
        );
        assert_eq!(answers[0]["result"]["content"][0]["text"], READ_FIRST);
        assert_eq!(answers[1]["result"]["isError"], false);
        assert_eq!(answers[2]["result"]["isError"], false);
        drop(server);
        assert_eq!(window.join().unwrap().plain_text(), "标题\n二。");
    }

    #[test]
    fn a_file_of_one_kind_read_does_not_tell_of_another() {
        let mut server = Server::new(test_address("kinds"));
        server.unread = vec![Kind::Document, Kind::Presentation];
        assert!(server.has_read_for("set_cells"));
        assert!(!server.has_read_for("replace_paragraph"));
        // Of whichever was used last.
        assert!(server.has_read_for("undo"));
        server.unread = Kind::ALL.to_vec();
        assert!(!server.has_read_for("undo"));
    }

    #[test]
    fn unknown_protocol_versions_get_the_newest() {
        let mut server = Server::new(test_address("version"));
        let answers = exchange(
            &mut server,
            &[json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                      "params": { "protocolVersion": "2099-01-01" } })],
        );
        assert_eq!(answers[0]["result"]["protocolVersion"], "2025-11-25");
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
