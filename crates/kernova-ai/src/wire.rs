//! The three APIs, each a way to write a conversation as a request and to
//! read the answer as it streams in.

mod chat;
mod claude;
mod responses;

pub(crate) use claude::VERSION as CLAUDE_VERSION;

use crate::conversation::{Conversation, Raw, Reply, ToolCall, Turn};
use crate::error::AiError;
use crate::sse::Event;
use crate::{Key, Service};
use serde_json::{Value, json};

/// A piece of an answer, as it comes.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// More of the answer's text.
    Text(String),
    /// The model is thinking; what it thinks is not shown.
    Thinking,
    /// The model is writing a call to `tool`, `characters` of it so far.
    Calling { tool: String, characters: usize },
}

/// Reads one answer from its events.
pub(crate) trait Decoder {
    /// Takes the next event in and gives what is new in it.
    fn take(&mut self, event: &Event, key: Option<&Key>) -> Result<Option<Piece>, AiError>;

    /// Whether the answer is whole. A stream that ends before that was cut.
    fn is_done(&self) -> bool;

    /// The answer, once it is whole.
    fn finish(self: Box<Self>) -> Reply;
}

/// What to ask besides the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask<'a> {
    pub(crate) model: &'a str,
    /// The longest answer the model can give, when it is known.
    pub(crate) longest: Option<u64>,
}

/// The path of the request under the service's address.
pub(crate) fn path(service: Service) -> &'static str {
    match service {
        Service::Claude => "/messages",
        Service::OpenAi => "/responses",
        Service::Custom => "/chat/completions",
    }
}

pub(crate) fn request(service: Service, ask: &Ask<'_>, conversation: &Conversation) -> Value {
    match service {
        Service::Claude => claude::request(ask, conversation),
        Service::OpenAi => responses::request(ask, conversation),
        Service::Custom => chat::request(ask, conversation),
    }
}

pub(crate) fn decoder(service: Service) -> Box<dyn Decoder> {
    match service {
        Service::Claude => Box::<claude::Claude>::default(),
        Service::OpenAi => Box::<responses::Responses>::default(),
        Service::Custom => Box::<chat::Chat>::default(),
    }
}

/// The answer as `service` gave it, if it was that service that gave it.
fn own_words(reply: &Reply, service: Service) -> Option<&Value> {
    reply
        .raw
        .as_ref()
        .filter(|raw| raw.service == service)
        .map(|raw| &raw.content)
}

fn raw(service: Service, content: Value) -> Option<Raw> {
    Some(Raw { service, content })
}

/// The arguments of a call: an object, or the text that is not one. A tool
/// without arguments is often called with no text at all.
fn arguments(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Err(text.to_owned()),
    }
}

/// The arguments to send back for a call: what they were, or, for those
/// that were not JSON, an object that holds the text.
fn arguments_sent(call: &ToolCall) -> Value {
    match &call.arguments {
        Ok(value) => value.clone(),
        Err(text) => json!({ "INVALID_JSON": text }),
    }
}

/// Every turn of the conversation written by `turn`, one after the other.
fn each_turn(conversation: &Conversation, turn: impl Fn(&Turn) -> Vec<Value>) -> Vec<Value> {
    conversation.turns().iter().flat_map(turn).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::conversation::{Stop, ToolResult, ToolSpec};

    /// Feeds `events`, each a name and its data, to a decoder; gives the
    /// pieces and the answer.
    pub(crate) fn decode(
        service: Service,
        events: &[(&str, Value)],
    ) -> Result<(Vec<Piece>, Reply), AiError> {
        let mut decoder = decoder(service);
        let mut pieces = Vec::new();
        for (name, data) in events {
            let event = Event {
                name: (*name).to_owned(),
                data: match data {
                    Value::String(text) => text.clone(),
                    data => data.to_string(),
                },
            };
            pieces.extend(decoder.take(&event, None)?);
        }
        assert!(decoder.is_done(), "the answer is whole");
        Ok((pieces, decoder.finish()))
    }

    pub(crate) fn text_of(pieces: &[Piece]) -> String {
        pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn a_tool() -> ToolSpec {
        ToolSpec {
            name: "search".into(),
            description: "Finds text".into(),
            schema: json!({
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"],
            }),
        }
    }

    /// A question, `reply`, and the results of its calls.
    pub(crate) fn conversation(reply: Reply) -> Conversation {
        let mut conversation = Conversation::new("Be brief.", vec![a_tool()]);
        conversation.ask("改一下", Some("{\"text\":\"原文\"}".into()));
        let results = conversation
            .answered(reply)
            .into_iter()
            .map(|call| ToolResult {
                id: call.id,
                outcome: Ok("[]".into()),
            })
            .collect();
        conversation.ran(results);
        conversation
    }

    pub(crate) const ASK: Ask<'static> = Ask {
        model: "model-1",
        longest: None,
    };

    fn foreign_reply() -> Reply {
        Reply {
            text: "我找一下。".into(),
            calls: vec![ToolCall {
                id: "functions.search:0".into(),
                name: "search".into(),
                arguments: Ok(json!({ "query": "a" })),
            }],
            stop: Stop::Tools,
            raw: None,
        }
    }

    #[test]
    fn another_services_answer_is_written_anew() {
        let conversation = conversation(foreign_reply());

        let claude = request(Service::Claude, &ASK, &conversation);
        assert_eq!(
            claude["messages"][1]["content"],
            json!([
                { "type": "text", "text": "我找一下。" },
                { "type": "tool_use", "id": "functions_search_0", "name": "search", "input": { "query": "a" } },
            ])
        );
        assert_eq!(
            claude["messages"][2]["content"][0]["tool_use_id"],
            "functions_search_0"
        );

        let openai = request(Service::OpenAi, &ASK, &conversation);
        assert_eq!(openai["input"][2]["type"], "function_call");
        assert_eq!(openai["input"][2]["arguments"], "{\"query\":\"a\"}");
        assert_eq!(
            openai["input"][3],
            json!({ "type": "function_call_output", "call_id": "functions.search:0", "output": "[]" })
        );

        let chat = request(Service::Custom, &ASK, &conversation);
        assert_eq!(
            chat["messages"][2]["tool_calls"][0]["id"],
            "functions.search:0"
        );
        assert_eq!(
            chat["messages"][3],
            json!({ "role": "tool", "tool_call_id": "functions.search:0", "content": "[]" })
        );
    }

    #[test]
    fn what_was_sent_stays_the_same_as_the_conversation_grows() {
        let mut conversation = conversation(foreign_reply());
        for (service, turns) in [
            (Service::Claude, "messages"),
            (Service::OpenAi, "input"),
            (Service::Custom, "messages"),
        ] {
            let before = request(service, &ASK, &conversation);
            conversation.ask("再来", None);
            let after = request(service, &ASK, &conversation);
            let (before_turns, after_turns) = (
                before[turns].as_array().unwrap(),
                after[turns].as_array().unwrap(),
            );
            assert!(after_turns.len() > before_turns.len());
            assert_eq!(after_turns[..before_turns.len()], before_turns[..]);
            for (field, value) in before.as_object().unwrap() {
                if field != turns {
                    assert_eq!(&after[field], value, "{field}");
                }
            }
        }
    }

    #[test]
    fn arguments_are_an_object_or_kept_as_text() {
        assert_eq!(arguments(""), Ok(json!({})));
        assert_eq!(arguments("{\"a\":1}"), Ok(json!({ "a": 1 })));
        assert_eq!(arguments("{\"a\":"), Err("{\"a\":".into()));
        assert_eq!(arguments("[1]"), Err("[1]".into()));
    }
}
