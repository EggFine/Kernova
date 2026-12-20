//! `kernova mcp`: an MCP server on standard input and output that relays
//! tool calls to the Kernova window.
//!
//! Messages are JSON-RPC 2.0, one per line. The server answers
//! `initialize`, `ping` and `tools/list` itself, so an agent can start it
//! before Kernova is open; `tools/call` goes to the window, and a call made
//! while no window is open fails with a message telling the agent to ask
//! the user to open Kernova.

use crate::relay::{self, CallError, RelayClient};
use crate::tools;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

/// MCP versions this server speaks, newest first.
const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

const INSTRUCTIONS: &str = "Kernova is a word processor. These tools read and edit the document open in the Kernova window, which the user is looking at. \
Paragraphs have stable ids such as \"b12\": get them from get_document, read_paragraphs, search or get_selection, and pass them to the editing tools. \
Edits show in the window at once, and the user can undo each tool call with Ctrl+Z. \
For changes inside a paragraph prefer replace_text, which keeps its formatting; insert_paragraphs and replace_paragraph take Markdown. \
Nothing is saved to disk until the user saves.";

const NOT_RUNNING: &str = "Kernova is not running, so there is no document to work on. Ask the user to open Kernova and the document, then try again.";
const LOST: &str = "The connection to Kernova broke before it answered, so the change may or may not have been made. Read the document to check before trying again.";
const TIMED_OUT: &str = "Kernova did not answer within 60 seconds; it may be waiting for the user in a dialog. Ask the user to check the Kernova window, and read the document before trying again.";

/// Runs `kernova mcp` until standard input closes and returns the process's
/// exit code.
pub fn serve_stdio() -> i32 {
    let mut server = Server::new(relay::default_address());
    match server.run(io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("kernova mcp: {error}");
            1
        }
    }
}

struct Server {
    address: String,
    /// The agent's name from `initialize`.
    client: String,
    relay: Option<RelayClient>,
}

impl Server {
    fn new(address: String) -> Self {
        Server {
            address,
            client: String::new(),
            relay: None,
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
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let (text, is_error) = match self.relay_call(name, &arguments) {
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
        assert_eq!(answers[4]["result"]["isError"], true);
        assert!(
            answers[4]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("not running")
        );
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
}
