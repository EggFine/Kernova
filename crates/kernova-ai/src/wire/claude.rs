//! Anthropic's Messages API, version 2026-10-21.
//!
//! Thinking is left at the model's own setting, and sampling parameters are
//! never sent: the API refuses them. An answer goes back exactly as it
//! came, its signed thinking blocks included.

use super::{Ask, Decoder, Piece, arguments, arguments_sent, each_turn, own_words, raw};
use crate::conversation::{Conversation, Reply, Stop, ToolCall, Turn};
use crate::error::{AiError, ErrorKind};
use crate::sse::Event;
use crate::{Key, Service};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const VERSION: &str = "2026-10-21";

/// How long an answer may be, its thinking included, for a model whose
/// limit is not known: what every model still served can give.
const LONGEST: u64 = 32_000;
/// The most asked for, whatever the model can give.
const LONGEST_ASKED: u64 = 64_000;

pub(super) fn request(ask: &Ask<'_>, conversation: &Conversation) -> Value {
    let mut request = json!({
        "model": ask.model,
        "max_tokens": ask.longest.map_or(LONGEST, |longest| longest.min(LONGEST_ASKED)),
        "stream": true,
        "system": conversation.system(),
        "messages": each_turn(conversation, message),
        // What stays the same from one request to the next is read from the
        // service's cache, which costs less and is quicker.
        "cache_control": { "type": "ephemeral" },
    });
    if !conversation.tools().is_empty() {
        let tools: Vec<Value> = conversation
            .tools()
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.schema,
                    // Long arguments stream as they are written, rather
                    // than in one piece at the end. They are checked here.
                    "eager_input_streaming": true,
                })
            })
            .collect();
        request["tools"] = Value::Array(tools);
    }
    request
}

fn message(turn: &Turn) -> Vec<Value> {
    let (role, content) = match turn {
        Turn::User { context, text } => {
            let blocks = context
                .iter()
                .chain([text])
                .map(|text| json!({ "type": "text", "text": text }))
                .collect();
            ("user", blocks)
        }
        Turn::Assistant(reply) => {
            let content = match own_words(reply, Service::Claude) {
                Some(Value::Array(blocks)) => blocks.clone(),
                _ => rewritten(reply),
            };
            ("assistant", content)
        }
        Turn::Results(results) => {
            let blocks = results
                .iter()
                .map(|result| {
                    let mut block = json!({
                        "type": "tool_result",
                        "tool_use_id": id(&result.id),
                        "content": result.outcome.as_ref().unwrap_or_else(|why| why),
                    });
                    if result.outcome.is_err() {
                        block["is_error"] = json!(true);
                    }
                    block
                })
                .collect();
            ("user", blocks)
        }
    };
    if content.is_empty() {
        return Vec::new();
    }
    vec![json!({ "role": role, "content": content })]
}

/// Another service's answer as this one would have given it.
fn rewritten(reply: &Reply) -> Vec<Value> {
    let mut blocks = Vec::new();
    if !reply.text.trim().is_empty() {
        blocks.push(json!({ "type": "text", "text": reply.text }));
    }
    blocks.extend(reply.calls.iter().map(|call| {
        json!({
            "type": "tool_use",
            "id": id(&call.id),
            "name": call.name,
            "input": arguments_sent(call),
        })
    }));
    blocks
}

/// The id of a call as this API takes it: letters, digits, `_` and `-`.
fn id(id: &str) -> String {
    id.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c,
            _ => '_',
        })
        .collect()
}

/// An answer being read, block by block.
#[derive(Default)]
pub(super) struct Claude {
    blocks: BTreeMap<u64, Value>,
    /// The arguments of the calls so far, by block.
    arguments: BTreeMap<u64, String>,
    calls: BTreeMap<u64, ToolCall>,
    stop: Option<Stop>,
    done: bool,
}

impl Claude {
    fn delta(&mut self, index: u64, delta: &Value) -> Option<Piece> {
        let block = self.blocks.get_mut(&index)?;
        let text = |field: &str| delta[field].as_str().unwrap_or_default();
        let append = |block: &mut Value, field: &str, more: &str| {
            let mut whole = block[field].as_str().unwrap_or_default().to_owned();
            whole.push_str(more);
            block[field] = Value::String(whole);
        };
        match delta["type"].as_str()? {
            "text_delta" => {
                append(block, "text", text("text"));
                Some(Piece::Text(text("text").to_owned()))
            }
            "thinking_delta" => {
                append(block, "thinking", text("thinking"));
                Some(Piece::Thinking)
            }
            "signature_delta" => {
                block["signature"] = json!(text("signature"));
                None
            }
            "input_json_delta" => {
                let so_far = self.arguments.entry(index).or_default();
                so_far.push_str(text("partial_json"));
                Some(Piece::Calling {
                    tool: block["name"].as_str().unwrap_or_default().to_owned(),
                    characters: so_far.chars().count(),
                })
            }
            _ => None,
        }
    }

    /// A block is whole: a call's arguments can be read.
    fn end_block(&mut self, index: u64) {
        let Some(block) = self.blocks.get_mut(&index) else {
            return;
        };
        if block["type"] != "tool_use" {
            return;
        }
        // Without any text the arguments are those the block began with.
        let given = match self.arguments.get(&index) {
            Some(text) => arguments(text),
            None => Ok(block["input"].clone()),
        };
        let call = ToolCall {
            id: block["id"].as_str().unwrap_or_default().to_owned(),
            name: block["name"].as_str().unwrap_or_default().to_owned(),
            arguments: given,
        };
        block["input"] = arguments_sent(&call);
        self.calls.insert(index, call);
    }
}

impl Decoder for Claude {
    fn take(&mut self, event: &Event, key: Option<&Key>) -> Result<Option<Piece>, AiError> {
        let data: Value =
            serde_json::from_str(&event.data).map_err(|_| AiError::from(ErrorKind::Garbled))?;
        let index = data["index"].as_u64().unwrap_or_default();
        match data["type"].as_str().unwrap_or_default() {
            "content_block_start" => {
                let block = data["content_block"].clone();
                let piece = match block["type"].as_str() {
                    Some("thinking" | "redacted_thinking") => Some(Piece::Thinking),
                    Some("tool_use") => Some(Piece::Calling {
                        tool: block["name"].as_str().unwrap_or_default().to_owned(),
                        characters: 0,
                    }),
                    _ => None,
                };
                self.blocks.insert(index, block);
                Ok(piece)
            }
            "content_block_delta" => Ok(self.delta(index, &data["delta"])),
            "content_block_stop" => {
                self.end_block(index);
                Ok(None)
            }
            "message_delta" => {
                let delta = &data["delta"];
                self.stop = match delta["stop_reason"].as_str() {
                    None => self.stop.take(),
                    Some("tool_use") => Some(Stop::Tools),
                    Some("max_tokens" | "model_context_window_exceeded") => Some(Stop::Length),
                    Some("refusal") => Some(Stop::Refused(
                        delta["stop_details"]["explanation"]
                            .as_str()
                            .map(str::to_owned),
                    )),
                    Some(_) => Some(Stop::Done),
                };
                Ok(None)
            }
            "message_stop" => {
                self.done = true;
                Ok(None)
            }
            "error" => Err(AiError::from_event(&data, key)),
            // `message_start`, `ping`, and whatever is added later.
            _ => Ok(None),
        }
    }

    fn is_done(&self) -> bool {
        self.done
    }

    fn finish(self: Box<Self>) -> Reply {
        let stop = self.stop.unwrap_or(Stop::Done);
        // A block cut off before its end has no signature, or half of a
        // call: only an answer that ended by itself goes back as it came.
        let whole = matches!(stop, Stop::Done | Stop::Tools);
        let blocks: Vec<Value> = self.blocks.into_values().collect();
        let text = blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        Reply {
            text,
            calls: if whole {
                self.calls.into_values().collect()
            } else {
                Vec::new()
            },
            stop,
            raw: (whole && !blocks.is_empty())
                .then(|| raw(Service::Claude, Value::Array(blocks)))
                .flatten(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ASK, conversation, decode, text_of};
    use super::*;

    fn stream(stop_reason: &str) -> Vec<(&'static str, Value)> {
        let events = [
            json!({"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","content":[]}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
            json!({"type":"ping"}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"c2ln"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"我找"}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"一下。"}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"search","input":{}}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"错字\"}"}}),
            json!({"type":"content_block_stop","index":2}),
            json!({"type":"message_delta","delta":{"stop_reason":stop_reason,"stop_details":null},"usage":{"output_tokens":12}}),
            json!({"type":"message_stop"}),
        ];
        events.into_iter().map(|event| ("", event)).collect()
    }

    #[test]
    fn an_answer_with_a_call_is_read() {
        let (pieces, reply) = decode(Service::Claude, &stream("tool_use")).unwrap();
        assert_eq!(text_of(&pieces), "我找一下。");
        assert_eq!(pieces[0], Piece::Thinking);
        assert_eq!(
            pieces.last(),
            Some(&Piece::Calling {
                tool: "search".into(),
                characters: 14
            })
        );
        assert_eq!(reply.text, "我找一下。");
        assert_eq!(reply.stop, Stop::Tools);
        assert_eq!(
            reply.calls,
            [ToolCall {
                id: "toolu_1".into(),
                name: "search".into(),
                arguments: Ok(json!({ "query": "错字" })),
            }]
        );
    }

    #[test]
    fn an_answer_goes_back_as_it_came() {
        let (_, reply) = decode(Service::Claude, &stream("tool_use")).unwrap();
        let sent = request(&ASK, &conversation(reply));
        assert_eq!(
            sent["messages"],
            json!([
                { "role": "user", "content": [
                    { "type": "text", "text": "{\"text\":\"原文\"}" },
                    { "type": "text", "text": "改一下" },
                ]},
                { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "", "signature": "c2ln" },
                    { "type": "text", "text": "我找一下。" },
                    { "type": "tool_use", "id": "toolu_1", "name": "search", "input": { "query": "错字" } },
                ]},
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "toolu_1", "content": "[]" },
                ]},
            ])
        );
        assert_eq!(sent["tools"][0]["input_schema"]["type"], "object");
        assert_eq!(sent["max_tokens"], 32_000);
        for refused in ["temperature", "top_p", "top_k", "tool_choice"] {
            assert!(sent.get(refused).is_none());
        }
    }

    #[test]
    fn an_answer_cut_at_its_longest_runs_nothing() {
        let (_, reply) = decode(Service::Claude, &stream("max_tokens")).unwrap();
        assert_eq!(reply.stop, Stop::Length);
        assert!(reply.calls.is_empty() && reply.raw.is_none());
        let sent = request(&ASK, &conversation(reply));
        assert_eq!(
            sent["messages"][1]["content"],
            json!([{ "type": "text", "text": "我找一下。" }])
        );
    }

    #[test]
    fn a_refusal_says_why() {
        let mut events = stream("refusal");
        let at = events.len() - 2;
        events[at].1["delta"]["stop_details"] =
            json!({ "type": "refusal", "category": null, "explanation": "Not this." });
        let (_, reply) = decode(Service::Claude, &events).unwrap();
        assert_eq!(reply.stop, Stop::Refused(Some("Not this.".into())));
        assert!(reply.calls.is_empty());
    }

    #[test]
    fn an_error_in_the_stream_ends_it() {
        let events = [(
            "error",
            json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}),
        )];
        let error = decode(Service::Claude, &events).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Busy);
        assert_eq!(error.detail.as_deref(), Some("Overloaded"));
    }

    #[test]
    fn a_longer_answer_is_asked_for_up_to_a_point() {
        let longest = |longest| {
            let ask = Ask { longest, ..ASK };
            request(&ask, &Conversation::new("", Vec::new()))["max_tokens"].clone()
        };
        assert_eq!(longest(Some(8_000)), 8_000);
        assert_eq!(longest(Some(128_000)), 64_000);
    }
}
