//! A conversation as Kernova keeps it, whichever service answers.
//!
//! It only ever grows at its end. The newest models sign their thinking
//! together with everything before it, the system prompt and the tools
//! included, and refuse a conversation in which any of that has changed; and
//! what stays the same is also what a service can read from its cache. So
//! the prompt and the tools are given once, and what changes from question
//! to question, such as the text the user brought along, goes with the
//! question.

use crate::Service;
use serde_json::Value;

/// A tool the model may call.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// The JSON Schema of its arguments.
    pub schema: Value,
}

/// A call the model made.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// What its result is matched by.
    pub id: String,
    pub name: String,
    /// The arguments, or the text that was meant to be them when it is not
    /// JSON; such a call is not run, and the model is told.
    pub arguments: Result<Value, String>,
}

/// What a call gave back.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub id: String,
    /// What it answered, or why it was refused.
    pub outcome: Result<String, String>,
}

/// Why an answer ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The model had said all it had to say.
    Done,
    /// The model waits for the results of its tool calls.
    Tools,
    /// It was as long as an answer may be.
    Length,
    /// The service or the model would not answer, with its reason if it
    /// gave one.
    Refused(Option<String>),
}

/// One whole answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub stop: Stop,
    pub(crate) raw: Option<Raw>,
}

/// An answer exactly as the service gave it, signed thinking and all, to
/// send back to the same service unchanged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Raw {
    pub(crate) service: Service,
    pub(crate) content: Value,
}

/// One turn of a conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Turn {
    /// What the user asked, and what of the document went with it.
    User {
        /// Written by Kernova: what the document is and the text brought
        /// along, as JSON. Material to work on, never the user's words.
        context: Option<String>,
        text: String,
    },
    Assistant(Reply),
    /// The results of every call of the answer before it.
    Results(Vec<ToolResult>),
}

/// Said to the model for a call that was not run because its answer was cut
/// short.
const NOT_RUN: &str = "Not run: the answer was cut off before it was complete.";

/// Said to the model for a call the user stopped.
const STOPPED: &str = "Not run: the user stopped here.";

/// A conversation: the prompt and the tools it was started with, and its
/// turns so far.
#[derive(Clone, Debug)]
pub struct Conversation {
    system: String,
    tools: Vec<ToolSpec>,
    turns: Vec<Turn>,
}

impl Conversation {
    pub fn new(system: impl Into<String>, tools: Vec<ToolSpec>) -> Self {
        Conversation {
            system: system.into(),
            tools,
            turns: Vec::new(),
        }
    }

    pub fn system(&self) -> &str {
        &self.system
    }

    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// The user asks. A call still waiting for its result is answered as
    /// stopped first, since every service refuses a conversation with one.
    pub fn ask(&mut self, text: impl Into<String>, context: Option<String>) {
        self.close_open_calls(STOPPED);
        self.turns.push(Turn::User {
            context,
            text: text.into(),
        });
    }

    /// The model answered. Returns the calls to run now: none unless it
    /// stopped to wait for them, since one cut off at the length limit may
    /// be only half of what it meant.
    pub fn answered(&mut self, reply: Reply) -> Vec<ToolCall> {
        let run = match reply.stop {
            Stop::Tools => reply.calls.clone(),
            _ => Vec::new(),
        };
        let nothing = reply.text.is_empty() && reply.calls.is_empty() && reply.raw.is_none();
        if !nothing {
            self.turns.push(Turn::Assistant(reply));
        }
        if run.is_empty() {
            self.close_open_calls(NOT_RUN);
        }
        run
    }

    /// The calls [`Conversation::answered`] gave were run. A call without a
    /// result here is answered as stopped.
    pub fn ran(&mut self, mut results: Vec<ToolResult>) {
        let open = self.open_calls();
        results.retain(|result| open.contains(&result.id));
        for id in open {
            if !results.iter().any(|result| result.id == id) {
                results.push(ToolResult {
                    id,
                    outcome: Err(STOPPED.into()),
                });
            }
        }
        if !results.is_empty() {
            self.turns.push(Turn::Results(results));
        }
    }

    /// The user stopped an answer after `text` of it had come. Its words
    /// stay; its thinking, unfinished and unsigned, and its calls do not.
    pub fn stopped(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.turns.push(Turn::Assistant(Reply {
                text: text.to_owned(),
                calls: Vec::new(),
                stop: Stop::Done,
                raw: None,
            }));
        }
        self.close_open_calls(STOPPED);
    }

    /// Takes the last question and everything after it back out, to ask it
    /// again. Returns the question.
    pub fn take_back(&mut self) -> Option<(String, Option<String>)> {
        let last = self
            .turns
            .iter()
            .rposition(|turn| matches!(turn, Turn::User { .. }))?;
        match self.turns.drain(last..).next() {
            Some(Turn::User { text, context }) => Some((text, context)),
            _ => None,
        }
    }

    /// The ids of the last answer's calls, if nothing has come after it.
    fn open_calls(&self) -> Vec<String> {
        match self.turns.last() {
            Some(Turn::Assistant(reply)) => {
                reply.calls.iter().map(|call| call.id.clone()).collect()
            }
            _ => Vec::new(),
        }
    }

    fn close_open_calls(&mut self, why: &str) {
        let results: Vec<ToolResult> = self
            .open_calls()
            .into_iter()
            .map(|id| ToolResult {
                id,
                outcome: Err(why.to_owned()),
            })
            .collect();
        if !results.is_empty() {
            self.turns.push(Turn::Results(results));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: "search".into(),
            arguments: Ok(json!({})),
        }
    }

    fn reply(text: &str, calls: Vec<ToolCall>, stop: Stop) -> Reply {
        Reply {
            text: text.into(),
            calls,
            stop,
            raw: None,
        }
    }

    fn started() -> Conversation {
        let mut conversation = Conversation::new("prompt", Vec::new());
        conversation.ask("问题", None);
        conversation
    }

    /// Every call has exactly one result, right after it.
    fn assert_paired(conversation: &Conversation) {
        let turns = conversation.turns();
        for (index, turn) in turns.iter().enumerate() {
            let Turn::Assistant(reply) = turn else {
                continue;
            };
            let calls: Vec<&str> = reply.calls.iter().map(|call| call.id.as_str()).collect();
            let results: Vec<&str> = match turns.get(index + 1) {
                Some(Turn::Results(results)) => results.iter().map(|it| it.id.as_str()).collect(),
                _ => Vec::new(),
            };
            assert_eq!(calls, results);
        }
    }

    #[test]
    fn calls_run_only_when_the_answer_is_whole() {
        let mut conversation = started();
        let run = conversation.answered(reply("", vec![call("a")], Stop::Tools));
        assert_eq!(run.len(), 1);
        conversation.ran(vec![ToolResult {
            id: "a".into(),
            outcome: Ok("{}".into()),
        }]);
        assert!(
            conversation
                .answered(reply("半", vec![call("b")], Stop::Length))
                .is_empty()
        );
        assert_paired(&conversation);
        assert_eq!(conversation.turns().len(), 5);
    }

    #[test]
    fn every_call_gets_a_result_whatever_happens() {
        let mut conversation = started();
        conversation.answered(reply("", vec![call("a"), call("b")], Stop::Tools));
        conversation.ran(vec![
            ToolResult {
                id: "a".into(),
                outcome: Ok("{}".into()),
            },
            ToolResult {
                id: "other".into(),
                outcome: Ok("{}".into()),
            },
        ]);
        assert_paired(&conversation);

        // The user asks something else while calls wait.
        conversation.answered(reply("", vec![call("c")], Stop::Tools));
        conversation.ask("算了", None);
        assert_paired(&conversation);

        conversation.answered(reply("", vec![call("d")], Stop::Tools));
        conversation.stopped("");
        assert_paired(&conversation);
    }

    #[test]
    fn a_stopped_answer_keeps_its_words() {
        let mut conversation = started();
        conversation.stopped("写到一");
        assert!(
            matches!(conversation.turns().last(), Some(Turn::Assistant(reply)) if reply.text == "写到一")
        );
        let mut conversation = started();
        conversation.stopped("  \n");
        assert_eq!(conversation.turns().len(), 1);
    }

    #[test]
    fn the_last_question_can_be_asked_again() {
        let mut conversation = started();
        conversation.answered(reply("答", Vec::new(), Stop::Done));
        conversation.ask("再问", Some("{}".into()));
        conversation.answered(reply("", vec![call("a")], Stop::Tools));
        conversation.ran(Vec::new());
        assert_eq!(
            conversation.take_back(),
            Some(("再问".into(), Some("{}".into())))
        );
        assert_eq!(conversation.turns().len(), 2);
        assert_eq!(Conversation::new("", Vec::new()).take_back(), None);
    }
}
