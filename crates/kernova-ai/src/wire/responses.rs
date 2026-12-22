//! OpenAI's Responses API, asked to store nothing: every item of an answer,
//! its encrypted reasoning included, goes back in its order instead.

use super::{Ask, Decoder, Piece, arguments, arguments_sent, each_turn, own_words, raw};
use crate::conversation::{Conversation, Reply, Stop, ToolCall, Turn};
use crate::error::{AiError, ErrorKind};
use crate::sse::Event;
use crate::{Key, Service};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn request(ask: &Ask<'_>, conversation: &Conversation) -> Value {
    let mut request = json!({
        "model": ask.model,
        "instructions": conversation.system(),
        "input": each_turn(conversation, items),
        "store": false,
        "stream": true,
    });
    if !conversation.tools().is_empty() {
        let tools: Vec<Value> = conversation
            .tools()
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.schema,
                    // Strict schemas have no optional arguments, which
                    // most of these tools have.
                    "strict": false,
                })
            })
            .collect();
        request["tools"] = Value::Array(tools);
    }
    request
}

fn items(turn: &Turn) -> Vec<Value> {
    match turn {
        Turn::User { context, text } => {
            let content: Vec<Value> = context
                .iter()
                .chain([text])
                .map(|text| json!({ "type": "input_text", "text": text }))
                .collect();
            vec![json!({ "role": "user", "content": content })]
        }
        Turn::Assistant(reply) => match own_words(reply, Service::OpenAi) {
            Some(Value::Array(items)) => items.clone(),
            _ => rewritten(reply),
        },
        Turn::Results(results) => results
            .iter()
            .map(|result| {
                let output = match &result.outcome {
                    Ok(answer) => answer.clone(),
                    Err(why) => format!("Error: {why}"),
                };
                json!({ "type": "function_call_output", "call_id": result.id, "output": output })
            })
            .collect(),
    }
}

/// Another service's answer as this one would have given it.
fn rewritten(reply: &Reply) -> Vec<Value> {
    let mut items = Vec::new();
    if !reply.text.trim().is_empty() {
        items.push(json!({
            "role": "assistant",
            "content": [{ "type": "output_text", "text": reply.text }],
        }));
    }
    items.extend(reply.calls.iter().map(|call| {
        json!({
            "type": "function_call",
            "call_id": call.id,
            "name": call.name,
            "arguments": arguments_sent(call).to_string(),
        })
    }));
    items
}

/// An answer being read, item by item.
#[derive(Default)]
pub(super) struct Responses {
    /// The items that are whole, by their place.
    items: BTreeMap<u64, Value>,
    /// The name of each call being written, and how much of it there is.
    writing: BTreeMap<u64, (String, usize)>,
    refused: bool,
    stop: Option<Stop>,
}

impl Responses {
    /// The end of the answer. Its own list of items is the whole one, where
    /// it gives it.
    fn end(&mut self, response: &Value) {
        if let Some(output) = response["output"].as_array().filter(|it| !it.is_empty()) {
            self.items = (0..).zip(output.iter().cloned()).collect();
        }
        let reason = response["incomplete_details"]["reason"].as_str();
        let has_calls = self
            .items
            .values()
            .any(|item| item["type"] == "function_call");
        self.stop = Some(match reason {
            Some("content_filter") => Stop::Refused(None),
            Some(_) => Stop::Length,
            None if self.refused => Stop::Refused(None),
            None if has_calls => Stop::Tools,
            None => Stop::Done,
        });
    }
}

impl Decoder for Responses {
    fn take(&mut self, event: &Event, key: Option<&Key>) -> Result<Option<Piece>, AiError> {
        if event.data == "[DONE]" {
            return Ok(None);
        }
        let data: Value =
            serde_json::from_str(&event.data).map_err(|_| AiError::from(ErrorKind::Garbled))?;
        let index = data["output_index"].as_u64().unwrap_or_default();
        let delta = data["delta"].as_str().unwrap_or_default();
        match data["type"].as_str().unwrap_or_default() {
            "response.output_text.delta" => Ok(Some(Piece::Text(delta.to_owned()))),
            "response.refusal.delta" => {
                self.refused = true;
                Ok(Some(Piece::Text(delta.to_owned())))
            }
            "response.output_item.added" => Ok(match data["item"]["type"].as_str() {
                Some("reasoning") => Some(Piece::Thinking),
                Some("function_call") => {
                    let tool = data["item"]["name"].as_str().unwrap_or_default().to_owned();
                    self.writing.insert(index, (tool.clone(), 0));
                    Some(Piece::Calling {
                        tool,
                        characters: 0,
                    })
                }
                _ => None,
            }),
            "response.function_call_arguments.delta" => {
                Ok(self.writing.get_mut(&index).map(|(tool, characters)| {
                    *characters += delta.chars().count();
                    Piece::Calling {
                        tool: tool.clone(),
                        characters: *characters,
                    }
                }))
            }
            "response.output_item.done" => {
                self.items.insert(index, data["item"].clone());
                Ok(None)
            }
            "response.completed" | "response.incomplete" => {
                self.end(&data["response"]);
                Ok(None)
            }
            "response.failed" => Err(AiError::from_event(&data["response"], key)),
            "error" => Err(AiError::from_event(&data, key)),
            // `response.created` and the rest of how far it has got.
            _ => Ok(None),
        }
    }

    fn is_done(&self) -> bool {
        self.stop.is_some()
    }

    fn finish(self: Box<Self>) -> Reply {
        let stop = self.stop.unwrap_or(Stop::Done);
        let whole = matches!(stop, Stop::Done | Stop::Tools);
        let items: Vec<Value> = self.items.into_values().collect();
        let text = items
            .iter()
            .filter(|item| item["type"] == "message")
            .filter_map(|item| item["content"].as_array())
            .flatten()
            .filter_map(|part| part["text"].as_str().or_else(|| part["refusal"].as_str()))
            .collect::<Vec<_>>()
            .join("");
        let calls = items
            .iter()
            .filter(|item| whole && item["type"] == "function_call")
            .map(|item| ToolCall {
                id: item["call_id"].as_str().unwrap_or_default().to_owned(),
                name: item["name"].as_str().unwrap_or_default().to_owned(),
                arguments: arguments(item["arguments"].as_str().unwrap_or_default()),
            })
            .collect();
        Reply {
            text,
            calls,
            stop,
            raw: (whole && !items.is_empty())
                .then(|| raw(Service::OpenAi, Value::Array(items)))
                .flatten(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ASK, conversation, decode, text_of};
    use super::*;

    fn items() -> [Value; 3] {
        [
            json!({"id":"rs_1","type":"reasoning","summary":[],"encrypted_content":"ZW5j"}),
            json!({"id":"msg_1","type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":"我找一下。","annotations":[]}]}),
            json!({"id":"fc_1","type":"function_call","status":"completed","call_id":"call_1","name":"search","arguments":"{\"query\":\"错字\"}"}),
        ]
    }

    fn stream(end: Value) -> Vec<(&'static str, Value)> {
        let [reasoning, message, call] = items();
        let events = [
            json!({"type":"response.created","response":{"id":"resp_1","status":"in_progress","output":[]}}),
            json!({"type":"response.output_item.added","output_index":0,"item":{"id":"rs_1","type":"reasoning","summary":[]}}),
            json!({"type":"response.output_item.done","output_index":0,"item":reasoning}),
            json!({"type":"response.output_item.added","output_index":1,"item":{"id":"msg_1","type":"message","content":[]}}),
            json!({"type":"response.output_text.delta","item_id":"msg_1","output_index":1,"content_index":0,"delta":"我找"}),
            json!({"type":"response.output_text.delta","item_id":"msg_1","output_index":1,"content_index":0,"delta":"一下。"}),
            json!({"type":"response.output_item.done","output_index":1,"item":message}),
            json!({"type":"response.output_item.added","output_index":2,"item":{"id":"fc_1","type":"function_call","call_id":"call_1","name":"search","arguments":""}}),
            json!({"type":"response.function_call_arguments.delta","item_id":"fc_1","output_index":2,"delta":"{\"query\":"}),
            json!({"type":"response.function_call_arguments.delta","item_id":"fc_1","output_index":2,"delta":"\"错字\"}"}),
            json!({"type":"response.output_item.done","output_index":2,"item":call}),
            end,
        ];
        events.into_iter().map(|event| ("", event)).collect()
    }

    fn completed() -> Value {
        json!({"type":"response.completed","response":{"id":"resp_1","status":"completed","incomplete_details":null,"output":items()}})
    }

    #[test]
    fn an_answer_with_a_call_is_read_and_goes_back_as_it_came() {
        let (pieces, reply) = decode(Service::OpenAi, &stream(completed())).unwrap();
        assert_eq!(text_of(&pieces), "我找一下。");
        assert_eq!(
            pieces.last(),
            Some(&Piece::Calling {
                tool: "search".into(),
                characters: 14
            })
        );
        assert_eq!(reply.stop, Stop::Tools);
        assert_eq!(reply.calls[0].arguments, Ok(json!({ "query": "错字" })));

        let sent = request(&ASK, &conversation(reply));
        let [reasoning, message, call] = items();
        assert_eq!(
            sent["input"],
            json!([
                { "role": "user", "content": [
                    { "type": "input_text", "text": "{\"text\":\"原文\"}" },
                    { "type": "input_text", "text": "改一下" },
                ]},
                reasoning, message, call,
                { "type": "function_call_output", "call_id": "call_1", "output": "[]" },
            ])
        );
        assert_eq!(sent["store"], false);
    }

    #[test]
    fn an_end_without_items_uses_those_that_came() {
        let end = json!({"type":"response.completed","response":{"output":[]}});
        let (_, reply) = decode(Service::OpenAi, &stream(end)).unwrap();
        assert_eq!((reply.text.as_str(), reply.calls.len()), ("我找一下。", 1));
    }

    #[test]
    fn an_answer_cut_at_its_longest_runs_nothing() {
        let end = json!({"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"},"output":[]}});
        let (_, reply) = decode(Service::OpenAi, &stream(end)).unwrap();
        assert_eq!(reply.stop, Stop::Length);
        assert!(reply.calls.is_empty() && reply.raw.is_none());
    }

    #[test]
    fn a_failed_answer_says_why() {
        let failed = json!({"type":"response.failed","response":{"status":"failed","error":{"code":"server_error","message":"The model failed."}}});
        let error = decode(Service::OpenAi, &[("", failed)]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Busy);
        assert_eq!(error.detail.as_deref(), Some("The model failed."));

        let limited =
            json!({"type":"error","code":"rate_limit_exceeded","message":"Slow down","param":null});
        let error = decode(Service::OpenAi, &[("error", limited)]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Limited);
    }
}
