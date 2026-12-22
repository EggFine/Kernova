//! OpenAI's Chat Completions API, as the many servers that copy it give it.
//!
//! They differ in the small things, so this asks for no more than all of
//! them take, and reads what some leave out: the index or the id of a call,
//! the closing `[DONE]`. What a model thought (`reasoning_content`) goes
//! back with its answer, as DeepSeek refuses a conversation with tools
//! without it.

use super::{Ask, Decoder, Piece, arguments, arguments_sent, each_turn, own_words, raw};
use crate::conversation::{Conversation, Reply, Stop, ToolCall, Turn};
use crate::error::{AiError, ErrorKind};
use crate::sse::Event;
use crate::{Key, Service};
use serde_json::{Map, Value, json};

/// Where some models write their thinking into the answer itself.
const THINK: (&str, &str) = ("<think>", "</think>");

pub(super) fn request(ask: &Ask<'_>, conversation: &Conversation) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": conversation.system() })];
    messages.extend(each_turn(conversation, message));
    let mut request = json!({
        "model": ask.model,
        "messages": messages,
        "stream": true,
    });
    if !conversation.tools().is_empty() {
        let tools: Vec<Value> = conversation
            .tools()
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.schema,
                    },
                })
            })
            .collect();
        request["tools"] = Value::Array(tools);
    }
    request
}

fn message(turn: &Turn) -> Vec<Value> {
    match turn {
        // One text: not every server takes a list of parts.
        Turn::User { context, text } => {
            let content = match context {
                Some(context) => format!("{context}\n\n{text}"),
                None => text.clone(),
            };
            vec![json!({ "role": "user", "content": content })]
        }
        Turn::Assistant(reply) => match own_words(reply, Service::Custom) {
            Some(message) => vec![message.clone()],
            None => vec![written(&reply.text, None, &reply.calls)],
        },
        Turn::Results(results) => results
            .iter()
            .map(|result| {
                let content = match &result.outcome {
                    Ok(answer) => answer.clone(),
                    Err(why) => format!("Error: {why}"),
                };
                json!({ "role": "tool", "tool_call_id": result.id, "content": content })
            })
            .collect(),
    }
}

/// An answer as a message of the conversation.
fn written(text: &str, thinking: Option<&str>, calls: &[ToolCall]) -> Value {
    let mut message = Map::new();
    message.insert("role".into(), json!("assistant"));
    message.insert("content".into(), json!(text));
    if let Some(thinking) = thinking {
        message.insert("reasoning_content".into(), json!(thinking));
    }
    if !calls.is_empty() {
        let calls: Vec<Value> = calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {
                        "name": call.name,
                        "arguments": arguments_sent(call).to_string(),
                    },
                })
            })
            .collect();
        message.insert("tool_calls".into(), Value::Array(calls));
    }
    Value::Object(message)
}

/// A call as far as it has come.
#[derive(Default)]
struct Part {
    index: Option<u64>,
    id: String,
    name: String,
    arguments: String,
}

/// An answer being read, chunk by chunk.
#[derive(Default)]
pub(super) struct Chat {
    text: String,
    /// The start of the answer, held back while it may be [`THINK`]'s.
    held: String,
    in_think: bool,
    past_think: bool,
    thinking: Option<String>,
    calls: Vec<Part>,
    stop: Option<Stop>,
    done: bool,
}

impl Chat {
    /// Takes more of the answer's text in, and gives what of it is to show:
    /// not what the model thought, where it writes that at the start
    /// between `<think>` and `</think>`.
    fn text(&mut self, more: &str) -> Option<Piece> {
        if self.past_think {
            self.text.push_str(more);
            return Some(Piece::Text(more.to_owned()));
        }
        self.held.push_str(more);
        let start = self.held.trim_start();
        if !self.in_think {
            if start.is_empty() || (start.len() < THINK.0.len() && THINK.0.starts_with(start)) {
                return None;
            }
            self.in_think = start.starts_with(THINK.0);
            if !self.in_think {
                self.past_think = true;
                let held = std::mem::take(&mut self.held);
                return self.text(&held);
            }
        }
        let Some((_, after)) = start.split_once(THINK.1) else {
            return Some(Piece::Thinking);
        };
        let after = after.trim_start().to_owned();
        self.held.clear();
        self.past_think = true;
        if after.is_empty() {
            return Some(Piece::Thinking);
        }
        self.text(&after)
    }

    /// The call a piece of one belongs to: by its index, or, without one,
    /// a new call for a new id and the last call otherwise.
    fn part(&mut self, piece: &Value) -> &mut Part {
        let index = piece["index"].as_u64();
        let id = piece["id"].as_str().filter(|id| !id.is_empty());
        let at = match index {
            Some(index) => self.calls.iter().position(|part| part.index == Some(index)),
            None => match id {
                Some(id) => self.calls.iter().position(|part| part.id == id),
                None => self.calls.len().checked_sub(1),
            },
        };
        let at = at.unwrap_or_else(|| {
            self.calls.push(Part {
                index,
                ..Part::default()
            });
            self.calls.len() - 1
        });
        let part = &mut self.calls[at];
        if let Some(id) = id {
            part.id = id.to_owned();
        }
        part
    }
}

impl Decoder for Chat {
    fn take(&mut self, event: &Event, key: Option<&Key>) -> Result<Option<Piece>, AiError> {
        if event.data.trim() == "[DONE]" {
            self.done = true;
            return Ok(None);
        }
        let data: Value =
            serde_json::from_str(&event.data).map_err(|_| AiError::from(ErrorKind::Garbled))?;
        if data.get("error").is_some_and(|error| !error.is_null()) {
            return Err(AiError::from_event(&data, key));
        }
        // The last chunk, with how much was used, has no choice in it.
        let Some(choice) = data["choices"].get(0) else {
            return Ok(None);
        };
        let delta = &choice["delta"];
        let mut piece = None;
        for field in ["reasoning_content", "reasoning"] {
            if let Some(more) = delta[field].as_str() {
                if field == "reasoning_content" {
                    self.thinking.get_or_insert_default().push_str(more);
                }
                if !more.is_empty() {
                    piece = Some(Piece::Thinking);
                }
            }
        }
        if let Some(more) = delta["content"].as_str().filter(|more| !more.is_empty()) {
            piece = self.text(more);
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let part = self.part(call);
            if let Some(name) = call["function"]["name"].as_str() {
                part.name.push_str(name);
            }
            match &call["function"]["arguments"] {
                Value::String(more) => part.arguments.push_str(more),
                // Some servers give them as JSON rather than as its text.
                Value::Object(whole) => part.arguments = Value::Object(whole.clone()).to_string(),
                _ => {}
            }
            piece = Some(Piece::Calling {
                tool: part.name.clone(),
                characters: part.arguments.chars().count(),
            });
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.stop = Some(match reason {
                "length" => Stop::Length,
                "content_filter" => Stop::Refused(None),
                _ if !self.calls.is_empty() => Stop::Tools,
                _ => Stop::Done,
            });
        }
        Ok(piece)
    }

    fn is_done(&self) -> bool {
        // Some servers just hang up once they have said why they stopped.
        self.done || self.stop.is_some()
    }

    fn finish(mut self: Box<Self>) -> Reply {
        // An answer so short that it was still held back.
        if !self.past_think && !self.in_think {
            let held = std::mem::take(&mut self.held);
            self.text.push_str(&held);
        }
        let stop = match self.stop.take() {
            Some(stop) => stop,
            None if self.calls.is_empty() => Stop::Done,
            None => Stop::Tools,
        };
        let whole = matches!(stop, Stop::Done | Stop::Tools);
        let calls: Vec<ToolCall> = std::mem::take(&mut self.calls)
            .into_iter()
            .enumerate()
            .filter(|_| whole)
            .map(|(place, part)| ToolCall {
                id: if part.id.is_empty() {
                    format!("call_{place}")
                } else {
                    part.id
                },
                name: part.name,
                arguments: arguments(&part.arguments),
            })
            .collect();
        let nothing = self.text.is_empty() && calls.is_empty();
        let message = written(&self.text, self.thinking.as_deref(), &calls);
        Reply {
            text: self.text,
            calls,
            stop,
            raw: (whole && !nothing)
                .then(|| raw(Service::Custom, message))
                .flatten(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ASK, conversation, decode, text_of};
    use super::*;

    fn chunk(delta: Value, finish: Option<&str>) -> (&'static str, Value) {
        (
            "",
            json!({"id":"c1","object":"chat.completion.chunk","choices":[{"index":0,"delta":delta,"finish_reason":finish}]}),
        )
    }

    fn done() -> (&'static str, Value) {
        ("", json!("[DONE]"))
    }

    #[test]
    fn an_answer_with_a_call_is_read_and_goes_back_with_its_thinking() {
        let events = [
            chunk(
                json!({"role":"assistant","content":"","reasoning_content":"先"}),
                None,
            ),
            chunk(json!({"reasoning_content":"找"}), None),
            chunk(json!({"content":"我找"}), None),
            chunk(json!({"content":"一下。"}), None),
            chunk(
                json!({"tool_calls":[{"index":0,"id":"call_9","type":"function","function":{"name":"search","arguments":""}}]}),
                None,
            ),
            chunk(
                json!({"tool_calls":[{"index":0,"id":null,"function":{"name":null,"arguments":"{\"query\":"}}]}),
                None,
            ),
            chunk(
                json!({"tool_calls":[{"index":0,"function":{"arguments":"\"错字\"}"}}]}),
                None,
            ),
            chunk(json!({}), Some("tool_calls")),
            ("", json!({"choices":[],"usage":{"total_tokens":3}})),
            done(),
        ];
        let (pieces, reply) = decode(Service::Custom, &events).unwrap();
        assert_eq!(text_of(&pieces), "我找一下。");
        assert_eq!(pieces[0], Piece::Thinking);
        assert_eq!(reply.stop, Stop::Tools);
        assert_eq!(reply.calls[0].arguments, Ok(json!({ "query": "错字" })));

        let sent = request(&ASK, &conversation(reply));
        assert_eq!(
            sent["messages"],
            json!([
                { "role": "system", "content": "Be brief." },
                { "role": "user", "content": "{\"text\":\"原文\"}\n\n改一下" },
                { "role": "assistant", "content": "我找一下。", "reasoning_content": "先找",
                  "tool_calls": [{ "id": "call_9", "type": "function",
                    "function": { "name": "search", "arguments": "{\"query\":\"错字\"}" } }] },
                { "role": "tool", "tool_call_id": "call_9", "content": "[]" },
            ])
        );
    }

    #[test]
    fn calls_without_an_index_or_an_id_are_told_apart() {
        let events = [
            chunk(
                json!({"tool_calls":[{"id":"a","function":{"name":"search","arguments":{"query":"1"}}}]}),
                None,
            ),
            chunk(
                json!({"tool_calls":[{"id":"b","function":{"name":"search","arguments":"{\"query\""}}]}),
                None,
            ),
            chunk(
                json!({"tool_calls":[{"function":{"arguments":":\"2\"}"}}]}),
                Some("stop"),
            ),
        ];
        let (_, reply) = decode(Service::Custom, &events).unwrap();
        assert_eq!(reply.stop, Stop::Tools);
        let calls: Vec<_> = reply
            .calls
            .iter()
            .map(|call| (call.id.as_str(), call.arguments.clone().unwrap()))
            .collect();
        assert_eq!(
            calls,
            [
                ("a", json!({ "query": "1" })),
                ("b", json!({ "query": "2" }))
            ]
        );

        let events = [chunk(
            json!({"tool_calls":[{"index":0,"function":{"name":"undo","arguments":""}}]}),
            Some("tool_calls"),
        )];
        let (_, reply) = decode(Service::Custom, &events).unwrap();
        assert_eq!(reply.calls[0].id, "call_0");
        assert_eq!(reply.calls[0].arguments, Ok(json!({})));
    }

    #[test]
    fn thinking_written_into_the_answer_is_left_out() {
        let read = |parts: &[&str]| {
            let mut events: Vec<_> = parts
                .iter()
                .map(|part| chunk(json!({ "content": part }), None))
                .collect();
            events.push(done());
            let (pieces, reply) = decode(Service::Custom, &events).unwrap();
            (text_of(&pieces), reply.text)
        };
        let same = |text: &str| (text.to_owned(), text.to_owned());
        assert_eq!(
            read(&["<th", "ink>想想", "</think>\n\n", "好", "的"]),
            same("好的")
        );
        assert_eq!(read(&["<think>想</think>好"]), same("好"));
        assert_eq!(read(&["1 < 2", " <think>"]), same("1 < 2 <think>"));
        // Held back to the end, and then not what it looked like.
        assert_eq!(read(&["<t"]).1, "<t");
    }

    #[test]
    fn an_error_in_a_chunk_ends_it() {
        let events = [(
            "",
            json!({"error":{"message":"model crashed","type":"server_error"}}),
        )];
        let error = decode(Service::Custom, &events).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Busy);
        assert_eq!(
            decode(Service::Custom, &[("", json!("<html>"))])
                .unwrap_err()
                .kind,
            ErrorKind::Garbled
        );
    }
}
