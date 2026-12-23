//! The revisions of MCP a client may speak. Up to 2025-11-25 a session
//! begins with `initialize`, where both agree on one. Since 2026-07-28 there
//! is no such handshake: each request says its revision itself, in `_meta`,
//! and so may each of a client's requests be answered by itself.

use serde_json::{Map, Value, json};

/// The revisions without a handshake.
const MODERN: [&str; 1] = ["2026-07-28"];
/// Those with one, newest first.
const WITH_HANDSHAKE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// How long a client may keep what it is told of the tools: they are the
/// same for as long as this process runs.
const FRESH: u64 = 60 * 60 * 1000;

/// An error as JSON-RPC has it.
#[derive(Debug, PartialEq)]
pub(super) struct Refused {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl Refused {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Refused {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn unknown_method(method: &str) -> Self {
        Refused::new(-32601, format!("Method not found: {method}"))
    }
}

/// Which rules a request goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Revision {
    /// Those of a session that began, or should have, with `initialize`.
    WithHandshake,
    /// Those of a request that says all there is to know itself.
    Modern,
}

impl Revision {
    pub fn of(method: &str, params: &Value) -> Result<Self, Refused> {
        if method == "initialize" {
            return Ok(Revision::WithHandshake);
        }
        let meta = params["_meta"].as_object();
        let given = |key: &str| meta.and_then(|meta| meta.get(key));
        let missing = |key: &str| Refused::new(-32602, format!("`_meta` must have `{key}`."));
        let Some(version) = given(VERSION) else {
            // Only a client that knows of the new way asks this, or says any
            // of the rest.
            let is_modern = method == "server/discover"
                || given(CAPABILITIES).is_some()
                || given(CLIENT).is_some();
            return match is_modern {
                true => Err(missing(VERSION)),
                false => Ok(Revision::WithHandshake),
            };
        };
        let version = version.as_str().ok_or_else(|| missing(VERSION))?;
        if WITH_HANDSHAKE.contains(&version) {
            return Ok(Revision::WithHandshake);
        }
        if !MODERN.contains(&version) {
            return Err(Refused {
                code: -32022,
                message: "Unsupported protocol version".into(),
                data: Some(json!({ "supported": supported(), "requested": version })),
            });
        }
        match given(CAPABILITIES) {
            Some(Value::Object(_)) => Ok(Revision::Modern),
            _ => Err(missing(CAPABILITIES)),
        }
    }

    /// The result of a method as this revision has it.
    pub fn result(self, method: &str, mut result: Value) -> Value {
        let Some(fields) = result.as_object_mut().filter(|_| self == Revision::Modern) else {
            return result;
        };
        fields.insert("resultType".into(), json!("complete"));
        if matches!(method, "server/discover" | "tools/list") {
            fields.insert("ttlMs".into(), json!(FRESH));
            fields.insert("cacheScope".into(), json!("public"));
        }
        let meta = fields
            .entry("_meta")
            .or_insert_with(|| Value::Object(Map::new()));
        meta[SERVER] = server_info();
        result
    }
}

/// The name the client gives with a request, if it does.
pub(super) fn client_of(params: &Value) -> Option<&str> {
    params["_meta"][CLIENT]["name"].as_str()
}

/// The revision to go by when a client asks for one in `initialize`.
pub(super) fn agreed(asked: Option<&str>) -> &'static str {
    let mut known = WITH_HANDSHAKE.into_iter();
    known
        .find(|version| Some(*version) == asked)
        .unwrap_or(WITH_HANDSHAKE[0])
}

/// Every revision, newest first.
pub(super) fn supported() -> Vec<&'static str> {
    MODERN.into_iter().chain(WITH_HANDSHAKE).collect()
}

pub(super) fn server_info() -> Value {
    json!({
        "name": "kernova",
        "title": "Kernova",
        "version": env!("CARGO_PKG_VERSION"),
    })
}
