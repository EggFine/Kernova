//! The window's side of MCP: answers agents' tool calls against the open
//! document, and keeps track of who is connected.

use super::Workspace;
use gpui_kit::{Context, Window};
use kernova_document::Origin;
use kernova_mcp::relay::{self, ConnectionId, RelayEvent, ToolCall};
use kernova_mcp::tools::{self, DocumentContext, Prepared, ToolError};
use std::collections::BTreeMap;

const NOT_AN_AGENT_CHANGE: &str =
    "The last change in the Kernova window is not one an agent made, so it is the user's to undo.";

const REPLACED: &str = "The user opened another document in Kernova since you last read it, so the paragraph ids you have belong to the old one. Read the document again before editing it.";

/// Agents connected to this window, and whether they can connect at all.
pub(super) struct McpLink {
    listening: bool,
    clients: BTreeMap<ConnectionId, Client>,
    /// Counts the documents opened in the window, so an edit based on what
    /// an agent read of an earlier document is refused.
    generation: u64,
}

struct Client {
    name: String,
    /// The generation of the document the agent last read or edited.
    seen: Option<u64>,
}

impl McpLink {
    pub(super) fn new() -> Self {
        McpLink {
            listening: false,
            clients: BTreeMap::new(),
            generation: 0,
        }
    }

    /// Notes that another document replaced the open one.
    pub(super) fn document_replaced(&mut self) {
        self.generation += 1;
    }

    /// Whether agents can connect to this window. Only one Kernova window
    /// listens at a time.
    pub(super) fn is_listening(&self) -> bool {
        self.listening
    }

    /// The names the connected agents gave, in the order they connected.
    pub(super) fn client_names(&self) -> Vec<&str> {
        self.clients
            .values()
            .map(|client| match client.name.as_str() {
                "" => "MCP 客户端",
                name => name,
            })
            .collect()
    }

    /// What the status bar says about MCP, if anything.
    pub(super) fn status(&self) -> Option<String> {
        if !self.listening {
            return Some("MCP 不可用".into());
        }
        let names = self.client_names();
        (!names.is_empty()).then(|| format!("MCP 已连接：{}", names.join("、")))
    }
}

impl Workspace {
    /// Starts listening for agents. Another Kernova window may already be
    /// listening, and then this one runs without MCP.
    pub(super) fn start_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(events) = relay::listen(&relay::default_address()) else {
            return;
        };
        self.mcp.listening = true;
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let handled = this.update_in(cx, |this, window, cx| {
                    this.on_mcp_event(event, window, cx);
                });
                if handled.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_mcp_event(&mut self, event: RelayEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            RelayEvent::Connected { connection, client } => {
                self.mcp.clients.insert(
                    connection,
                    Client {
                        name: client,
                        seen: None,
                    },
                );
                cx.notify();
            }
            RelayEvent::Disconnected { connection } => {
                self.mcp.clients.remove(&connection);
                cx.notify();
            }
            RelayEvent::Call(call) => self.answer_tool_call(call, window, cx),
        }
    }

    fn answer_tool_call(&mut self, call: ToolCall, window: &mut Window, cx: &mut Context<Self>) {
        let prepared = {
            let editor = self.editor.read(cx);
            let context = DocumentContext::new(editor.document(), editor.selection().range())
                .file_name(self.file_name())
                .modified(editor.is_modified());
            tools::prepare(call.tool(), call.arguments(), &context)
        };
        let generation = self.mcp.generation;
        let seen = self
            .mcp
            .clients
            .get(&call.connection())
            .and_then(|client| client.seen);
        let (decision, current) = decide(prepared, seen, generation);
        if current && let Some(client) = self.mcp.clients.get_mut(&call.connection()) {
            client.seen = Some(generation);
        }
        let answer = match decision {
            Err(refusal) => Err(refusal),
            Ok(Prepared::Read(answer)) => Ok(answer),
            Ok(Prepared::Edit(edit)) => self
                .editor
                .update(cx, |editor, cx| {
                    editor.edit_document(Origin::Mcp, window, cx, |tx| edit.apply(tx))
                })
                .map_err(|error| {
                    format!("Kernova could not make the change ({error}). Read the document again and retry.")
                }),
            Ok(Prepared::ExportPdf { path }) => self
                .editor
                .update(cx, |editor, _| editor.export_pdf(window))
                .map_err(|error| error.to_string())
                .and_then(|pdf| {
                    std::fs::write(&path, &pdf.bytes)
                        .map(|()| kernova_mcp::tools::pdf_exported(&path, Some(pdf.pages)))
                        .map_err(|error| format!("Could not write {}: {error}", path.display()))
                }),
            Ok(Prepared::Undo) => self.editor.update(cx, |editor, cx| {
                // Only an agent's change: the user's own typing is theirs to undo.
                match editor.undo_origin() {
                    Some(Origin::Mcp) => {}
                    Some(_) => return Err(NOT_AN_AGENT_CHANGE.to_owned()),
                    None => return Err("There is nothing to undo.".to_owned()),
                }
                editor.undo_action(window, cx);
                Ok(serde_json::json!({ "undone": true }))
            }),
        };
        call.reply(answer);
    }
}

/// Decides a prepared call from an agent that last knew document `seen`,
/// while document `generation` is open. Returns what to do, and whether the
/// agent now knows the open document: only a read, or an edit allowed
/// against it, shows that. A refused call must not, or a retry of an edit
/// based on the earlier document would go through.
fn decide(
    prepared: Result<Prepared, ToolError>,
    seen: Option<u64>,
    generation: u64,
) -> (Result<Prepared, String>, bool) {
    match prepared {
        Err(error) => (Err(error.message().to_owned()), false),
        Ok(Prepared::Edit(_)) if seen.is_some_and(|seen| seen != generation) => {
            (Err(REPLACED.to_owned()), false)
        }
        // Undoing shows nothing of what the document holds.
        Ok(Prepared::Undo) => (Ok(Prepared::Undo), false),
        Ok(prepared) => (Ok(prepared), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Document, Range};
    use serde_json::json;

    fn prepare(tool: &str, arguments: serde_json::Value) -> Result<Prepared, ToolError> {
        let doc = Document::new();
        let context = DocumentContext::new(&doc, Range::collapsed(doc.start()));
        tools::prepare(tool, &arguments, &context)
    }

    fn edit() -> Result<Prepared, ToolError> {
        prepare("insert_paragraphs", json!({ "markdown": "新段落" }))
    }

    #[test]
    fn edits_after_another_document_opened_wait_for_a_read() {
        // An agent that has not read anything yet may edit.
        let (decision, current) = decide(edit(), None, 0);
        assert!(matches!(decision, Ok(Prepared::Edit(_))) && current);

        // The user opened another document: the edit is refused, and so is
        // the same edit tried again.
        for _ in 0..2 {
            let (decision, current) = decide(edit(), Some(0), 1);
            assert_eq!(decision.err().as_deref(), Some(REPLACED));
            assert!(!current);
        }

        // A read brings the agent up to date, and then it may edit.
        let (decision, current) = decide(prepare("get_document", json!({})), Some(0), 1);
        assert!(matches!(decision, Ok(Prepared::Read(_))) && current);
        let (decision, current) = decide(edit(), Some(1), 1);
        assert!(matches!(decision, Ok(Prepared::Edit(_))) && current);
    }

    #[test]
    fn a_refused_call_does_not_count_as_a_read() {
        let (decision, current) = decide(
            prepare("read_paragraphs", json!({ "count": 0 })),
            Some(0),
            1,
        );
        assert!(decision.is_err());
        assert!(!current);
    }
}
