//! MCP as a client speaks it: up to 2025-11-25 a session begins with
//! `initialize`; since 2026-07-28 each request says all there is to know
//! itself. Servers of both kinds are about, so both are spoken.

use crate::problem::{Problem, ProblemKind};
use serde_json::{Map, Value, json};

/// The revision without a handshake.
pub(crate) const MODERN: &str = "2026-07-28";
/// Those with one, newest first.
const WITH_HANDSHAKE: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// Of 2024, which differs in nothing a program is asked here.
const FIRST: &str = "2024-11-05";

/// Which way a server is spoken to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Era {
    Modern,
    /// After a handshake, by the revision agreed on.
    Agreed(String),
}

impl Era {
    pub(crate) fn version(&self) -> &str {
        match self {
            Era::Modern => MODERN,
            Era::Agreed(version) => version,
        }
    }

    /// What the server's answer to `initialize` agrees to.
    pub(crate) fn agreed(result: &Value) -> Result<Self, Problem> {
        let version = result["protocolVersion"].as_str();
        let version = version.ok_or(ProblemKind::Garbled)?;
        match WITH_HANDSHAKE.contains(&version) || version == FIRST {
            true => Ok(Era::Agreed(version.to_owned())),
            false => Err(ProblemKind::Version.into()),
        }
    }
}

fn client() -> Value {
    json!({ "name": "kernova", "title": "Kernova", "version": env!("CARGO_PKG_VERSION") })
}

/// A request. It says that Kernova lets a server do nothing by itself: not
/// ask the user, not use their model, not see what folders there are.
pub(crate) fn request(era: &Era, id: u64, method: &str, mut params: Map<String, Value>) -> Value {
    if *era == Era::Modern {
        let meta = json!({
            "io.modelcontextprotocol/protocolVersion": MODERN,
            "io.modelcontextprotocol/clientInfo": client(),
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        params.insert("_meta".into(), meta);
    }
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

pub(crate) fn initialize(id: u64) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "initialize", "params": {
        "protocolVersion": WITH_HANDSHAKE[0],
        "capabilities": {},
        "clientInfo": client(),
    } })
}

pub(crate) fn initialized() -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
}

pub(crate) fn cancelled(id: u64) -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": { "requestId": id, "reason": "The user stopped it" } })
}

/// Why a server refused a request.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Refusal {
    pub code: i64,
    pub message: String,
    pub data: Value,
}

/// What a server gave for a request.
pub(crate) type Outcome = Result<Value, Refusal>;

/// Something a server sent.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Message {
    /// The outcome of the request with this number.
    Outcome(u64, Outcome),
    /// It asks something itself, as it could until 2026.
    Asks { id: Value, method: String },
    /// It tells something, or nothing that makes sense.
    Other,
}

/// What a server sent at once: one message, or, by one old revision,
/// several.
pub(crate) fn messages(sent: Value) -> Vec<Message> {
    match sent {
        Value::Array(all) => all.into_iter().map(message).collect(),
        one => vec![message(one)],
    }
}

fn message(mut sent: Value) -> Message {
    let id = sent.get("id").cloned().unwrap_or(Value::Null);
    if let Some(method) = sent["method"].as_str() {
        return match id.is_null() {
            true => Message::Other,
            false => Message::Asks {
                id,
                method: method.to_owned(),
            },
        };
    }
    let Some(id) = id.as_u64() else {
        return Message::Other;
    };
    let mut take = |field: &str| sent.get_mut(field).map(Value::take);
    match (take("result"), take("error")) {
        (Some(result), _) => Message::Outcome(id, Ok(result)),
        (None, Some(error)) => Message::Outcome(id, Err(refusal(&error))),
        _ => Message::Other,
    }
}

fn refusal(error: &Value) -> Refusal {
    Refusal {
        code: error["code"].as_i64().unwrap_or_default(),
        message: error["message"].as_str().unwrap_or_default().to_owned(),
        data: error["data"].clone(),
    }
}

/// The error in the body of an answer that was refused over HTTP, if it has
/// one, whatever request it names.
pub(crate) fn refusal_in(body: &Value) -> Option<Refusal> {
    let error = body.get("error").filter(|error| error["code"].is_i64())?;
    Some(refusal(error))
}

/// The answer to what a server asks: that it is there, and no to all else.
pub(crate) fn reply_to(id: Value, method: &str) -> Value {
    match method {
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        _ => json!({ "jsonrpc": "2.0", "id": id, "error": {
            "code": -32601, "message": "Kernova does not let a server ask this.",
        } }),
    }
}

/// What the outcome of `server/discover` says of a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Speaks {
    Modern,
    /// It wants a handshake.
    Handshake,
    /// Neither.
    Neither,
}

/// Errors only a modern server gives.
const UNSUPPORTED_VERSION: i64 = -32022;
const MODERN_ERRORS: [i64; 3] = [-32020, -32021, UNSUPPORTED_VERSION];

pub(crate) fn speaks(outcome: &Outcome) -> Speaks {
    let by_versions = |versions: &Value| {
        let versions = versions.as_array().into_iter().flatten();
        let versions: Vec<&str> = versions.filter_map(Value::as_str).collect();
        if versions.contains(&MODERN) {
            Speaks::Modern
        } else if versions.iter().any(|it| WITH_HANDSHAKE.contains(it)) {
            Speaks::Handshake
        } else {
            Speaks::Neither
        }
    };
    match outcome {
        Ok(result) if result["supportedVersions"].is_array() => {
            by_versions(&result["supportedVersions"])
        }
        Err(refusal) if refusal.code == UNSUPPORTED_VERSION => {
            by_versions(&refusal.data["supported"])
        }
        Err(refusal) if MODERN_ERRORS.contains(&refusal.code) => Speaks::Neither,
        _ => Speaks::Handshake,
    }
}

/// The result of a request that was to be done at once.
pub(crate) fn completed(result: Value) -> Result<Value, Problem> {
    match result["resultType"].as_str() {
        None | Some("complete") if result.is_object() => Ok(result),
        Some("input_required") => Err(ProblemKind::AsksBack.into()),
        _ => Err(ProblemKind::Garbled.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_known_by_what_it_says_to_the_first_question() {
        let error = |code: i64, data: Value| {
            Err(Refusal {
                code,
                message: String::new(),
                data,
            })
        };
        for (outcome, wanted) in [
            (
                Ok(json!({ "supportedVersions": ["2026-07-28"] })),
                Speaks::Modern,
            ),
            (
                Ok(json!({ "supportedVersions": ["2027-01-01", "2025-11-25"] })),
                Speaks::Handshake,
            ),
            (
                error(-32022, json!({ "supported": ["2027-01-01"] })),
                Speaks::Neither,
            ),
            (
                error(-32022, json!({ "supported": ["2025-06-18"] })),
                Speaks::Handshake,
            ),
            // What servers from before it say, each in its own way.
            (error(-32601, Value::Null), Speaks::Handshake),
            (error(-32602, Value::Null), Speaks::Handshake),
            (error(0, Value::Null), Speaks::Handshake),
            (Ok(json!({})), Speaks::Handshake),
        ] {
            assert_eq!(speaks(&outcome), wanted, "{outcome:?}");
        }
    }

    #[test]
    fn a_server_may_ask_but_gets_nothing() {
        let asks = json!({ "jsonrpc": "2.0", "id": "a", "method": "sampling/createMessage" });
        let [Message::Asks { id, method }] = &messages(asks)[..] else {
            panic!("it asks");
        };
        assert_eq!(reply_to(id.clone(), method)["error"]["code"], -32601);
        assert_eq!(reply_to(json!(1), "ping")["result"], json!({}));
        let wants = json!({ "resultType": "input_required", "inputRequests": {} });
        let problem = completed(wants).unwrap_err();
        assert_eq!(problem.kind, ProblemKind::AsksBack);
    }

    #[test]
    fn what_makes_no_sense_is_passed_over() {
        for sent in [
            json!(5),
            json!("x"),
            json!({}),
            json!({ "id": "x", "result": {} }),
        ] {
            assert_eq!(messages(sent), [Message::Other]);
        }
        let both = json!([{ "id": 1, "result": {} }, { "method": "notifications/message" }]);
        assert_eq!(
            messages(both),
            [Message::Outcome(1, Ok(json!({}))), Message::Other]
        );
    }
}
