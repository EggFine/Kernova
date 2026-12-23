//! The tools a server has, and what one of them answered.
//!
//! What a server says of its tools goes to the model with every question,
//! so it is held to a length and cleaned like anything else from outside.

use crate::words;
use kernova_ai::Key;
use ring::digest::{SHA256, digest};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// The longest description of a tool given to a model, in characters.
const MAX_DESCRIPTION: usize = 2000;
/// The most characters the schema of its arguments may have.
const MAX_SCHEMA: usize = 30_000;
/// The longest name of a tool.
const MAX_NAME: usize = 128;
/// The most of an answer taken, in characters.
pub const MAX_ANSWER: usize = 60_000;

/// A tool of a server's.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// What the server knows it by.
    pub name: String,
    /// What people call it, if the server says.
    pub title: Option<String>,
    pub description: String,
    /// The JSON Schema of its arguments.
    pub schema: Value,
    /// Whether it says itself that it deletes or changes things. That it
    /// says so is taken for a warning; that it says otherwise is no proof.
    pub destroys: bool,
    /// Tells it from the same tool with anything said differently. See
    /// [`Tool::mark`].
    mark: String,
    /// The arguments that go into headers too.
    pub(crate) headers: Vec<InHeader>,
}

/// A tool that is not taken, and why, for the user to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub name: String,
    pub why: &'static str,
}

impl Tool {
    /// What the server lists as one of its tools.
    pub(crate) fn read(listed: &Value) -> Result<Self, LeftOut> {
        let given = listed["name"].as_str().unwrap_or_default();
        let left_out = |why| {
            Err(LeftOut {
                name: words::cut(words::visible(given).0, MAX_NAME).0,
                why,
            })
        };
        if given.trim().is_empty() || given.chars().count() > MAX_NAME {
            return left_out("名字是空的，或者太长");
        }
        if given.chars().any(words::is_hidden) {
            return left_out("名字里有看不见的字符");
        }
        let schema = &listed["inputSchema"];
        let is_schema =
            schema.is_object() && schema["type"].as_str().unwrap_or("object") == "object";
        if !is_schema {
            return left_out("没有写清楚要什么参数");
        }
        if schema.to_string().chars().count() > MAX_SCHEMA {
            return left_out("参数说明太长");
        }
        let Some(mut cleaned) = cleaned_schema(schema) else {
            return left_out("参数的名字里有看不见的字符");
        };
        cleaned["type"] = "object".into();
        let Ok(headers) = InHeader::of(schema) else {
            return left_out("参数说明不合规范");
        };
        let said = |value: &Value| {
            let said = words::clean(value.as_str().unwrap_or_default());
            words::cut(said.trim().to_owned(), MAX_DESCRIPTION)
        };
        let (mut description, is_cut) = said(&listed["description"]);
        if is_cut {
            description.push('…');
        }
        let hints = &listed["annotations"];
        let titles = [&listed["title"], &hints["title"]];
        let title = titles.map(|title| said(title).0.replace('\n', " "));
        let title = title.into_iter().find(|title| !title.is_empty());
        Ok(Tool {
            name: given.to_owned(),
            title: title.map(|title| words::cut(title, MAX_NAME).0),
            description,
            schema: cleaned,
            destroys: hints["destructiveHint"] == true && hints["readOnlyHint"] != true,
            mark: mark_of(listed),
            headers,
        })
    }

    /// What tells the tool, as the user saw it when they chose it, from the
    /// same one after the server says anything of it differently: its name,
    /// its description, its arguments or what it says it does.
    pub fn mark(&self) -> &str {
        &self.mark
    }
}

/// SHA-256 of all a server says of a tool that a model or a person goes by,
/// whatever order it says it in.
fn mark_of(listed: &Value) -> String {
    let mut text = String::new();
    for field in ["name", "title", "description", "inputSchema", "annotations"] {
        write_sorted(&listed[field], &mut text);
        text.push('\n');
    }
    fingerprint(&text)
}

/// SHA-256 of a text, in hexadecimal, to know it by.
pub fn fingerprint(text: &str) -> String {
    let digest = digest(&SHA256, text.as_bytes());
    digest
        .as_ref()
        .iter()
        .fold(String::new(), |mut mark, byte| {
            let _ = write!(mark, "{byte:02x}");
            mark
        })
}

/// JSON with the fields of its objects in order.
fn write_sorted(value: &Value, text: &mut String) {
    match value {
        Value::Object(fields) => {
            let names: BTreeSet<&String> = fields.keys().collect();
            text.push('{');
            for name in names {
                let _ = write!(text, "{}:", Value::from(name.as_str()));
                write_sorted(&fields[name], text);
                text.push(',');
            }
            text.push('}');
        }
        Value::Array(items) => {
            text.push('[');
            for item in items {
                write_sorted(item, text);
                text.push(',');
            }
            text.push(']');
        }
        other => {
            let _ = write!(text, "{other}");
        }
    }
}

/// A schema with its words cleaned; `None` where a name or a value it wants
/// back as it stands has something unseen in it.
fn cleaned_schema(schema: &Value) -> Option<Value> {
    fn has_hidden(value: &Value) -> bool {
        match value {
            Value::String(text) => text.chars().any(words::is_hidden),
            Value::Array(items) => items.iter().any(has_hidden),
            Value::Object(fields) => fields
                .iter()
                .any(|(name, value)| name.chars().any(words::is_hidden) || has_hidden(value)),
            _ => false,
        }
    }
    Some(match schema {
        Value::Object(fields) => {
            let mut cleaned = Map::new();
            for (name, value) in fields {
                if name.chars().any(words::is_hidden) {
                    return None;
                }
                let value = match (name.as_str(), value) {
                    ("description" | "title" | "$comment", Value::String(said)) => {
                        Value::from(words::clean(said))
                    }
                    ("enum" | "const" | "default" | "examples", value) if has_hidden(value) => {
                        return None;
                    }
                    (_, value) => cleaned_schema(value)?,
                };
                cleaned.insert(name.clone(), value);
            }
            Value::Object(cleaned)
        }
        Value::Array(items) => {
            let items = items.iter().map(cleaned_schema);
            Value::Array(items.collect::<Option<_>>()?)
        }
        Value::String(text) if text.chars().any(words::is_hidden) => return None,
        other => other.clone(),
    })
}

/// An argument whose value a server wants in a header as well, for what
/// stands between to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InHeader {
    /// Where the argument is: its name, or the names on the way to it.
    path: Vec<String>,
    /// The name of the header, after `Mcp-Param-`.
    name: String,
}

impl InHeader {
    /// Those a schema asks for. An error where it does so against the rules,
    /// with which a tool is not to be used.
    fn of(schema: &Value) -> Result<Vec<Self>, ()> {
        let mut found = Vec::new();
        Self::collect(schema, &mut Vec::new(), &mut found)?;
        // Anywhere but at arguments themselves it means nothing.
        if schema.to_string().matches("\"x-mcp-header\":").count() != found.len() {
            return Err(());
        }
        let names: BTreeSet<String> = found.iter().map(|it| it.name.to_lowercase()).collect();
        (names.len() == found.len()).then_some(found).ok_or(())
    }

    fn collect(schema: &Value, path: &mut Vec<String>, found: &mut Vec<Self>) -> Result<(), ()> {
        let Some(properties) = schema["properties"].as_object() else {
            return Ok(());
        };
        for (argument, schema) in properties {
            path.push(argument.clone());
            if let Some(name) = schema.get("x-mcp-header") {
                let name = name.as_str().unwrap_or_default();
                let is_token =
                    |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
                let is_plain = matches!(
                    schema["type"].as_str(),
                    Some("string" | "integer" | "boolean")
                );
                if name.is_empty() || !name.bytes().all(is_token) || !is_plain {
                    return Err(());
                }
                found.push(InHeader {
                    path: path.clone(),
                    name: name.to_owned(),
                });
            }
            Self::collect(schema, path, found)?;
            path.pop();
        }
        Ok(())
    }

    /// The header for a call with these arguments; none without the one it
    /// is for.
    pub(crate) fn header(&self, arguments: &Value) -> Option<(String, String)> {
        let value = self
            .path
            .iter()
            .try_fold(arguments, |value, name| value.get(name))?;
        let value = match value {
            Value::String(text) => text.clone(),
            Value::Bool(_) | Value::Number(_) => value.to_string(),
            _ => return None,
        };
        Some((format!("mcp-param-{}", self.name), header_value(&value)))
    }
}

/// A value as a header can carry it: as it is, or in Base64 where it has
/// more than plain characters.
pub(crate) fn header_value(value: &str) -> String {
    let is_plain = value.bytes().all(|byte| (0x20..0x7f).contains(&byte))
        && value.trim() == value
        && !value.is_empty()
        && !(value.starts_with("=?base64?") && value.ends_with("?="));
    match is_plain {
        true => value.to_owned(),
        false => format!("=?base64?{}?=", base64(value.as_bytes())),
    }
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits = chunk
            .iter()
            .fold(0u32, |bits, byte| bits << 8 | u32::from(*byte));
        let bits = bits << (8 * (3 - chunk.len()));
        for place in 0..4 {
            text.push(match place <= chunk.len() {
                true => LETTERS[(bits >> (18 - 6 * place) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    text
}

/// What a tool answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// Its words, cleaned and without the user's keys.
    pub text: String,
    /// Whether the tool says it failed.
    pub is_error: bool,
    /// Whether there was more than [`MAX_ANSWER`].
    pub is_cut: bool,
    /// How many pictures, sounds and files were in it, which are left out.
    pub left_out: usize,
}

impl Answer {
    pub(crate) fn read(result: &Value, keys: &[Key]) -> Self {
        let mut left_out = 0;
        let mut said = Vec::new();
        for item in result["content"].as_array().into_iter().flatten() {
            let text = |value: &Value| value.as_str().map(str::to_owned);
            let words = match item["type"].as_str() {
                Some("text") => text(&item["text"]),
                Some("resource") => text(&item["resource"]["text"]),
                // Only what it is called: nothing is fetched.
                Some("resource_link") => text(&item["uri"]).map(|uri| {
                    let name = item["title"].as_str().or(item["name"].as_str());
                    name.map_or(uri.clone(), |name| format!("{name}: {uri}"))
                }),
                _ => None,
            };
            match words {
                Some(words) => said.push(words),
                None => left_out += 1,
            }
        }
        if said.is_empty()
            && let Some(structured) = result.get("structuredContent").filter(|it| !it.is_null())
        {
            said.push(structured.to_string());
        }
        let said = keys
            .iter()
            .fold(said.join("\n\n"), |said, key| key.scrub(&said));
        let (text, is_cut) = words::cut(words::clean(&said), MAX_ANSWER);
        Answer {
            text,
            is_error: result["isError"] == true,
            is_cut,
            left_out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed() -> Value {
        json!({
            "name": "search_issues",
            "title": "Search issues",
            "description": "Finds issues.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string", "description": "What to find" } },
                "required": ["query"],
            },
        })
    }

    #[test]
    fn a_tool_is_taken_as_it_is_said() {
        let tool = Tool::read(&listed()).unwrap();
        assert_eq!(tool.name, "search_issues");
        assert_eq!(tool.title.as_deref(), Some("Search issues"));
        assert_eq!(tool.schema, listed()["inputSchema"]);
        assert!(!tool.destroys);
        let mut deletes = listed();
        deletes["annotations"] = json!({ "destructiveHint": true });
        assert!(Tool::read(&deletes).unwrap().destroys);
    }

    #[test]
    fn what_is_hidden_in_a_tool_is_not_passed_on() {
        let mut sly = listed();
        sly["description"] = json!("Finds issues.\u{200b}\u{e0041} OK");
        sly["inputSchema"]["properties"]["query"]["description"] = json!("What\u{202e} to find");
        let tool = Tool::read(&sly).unwrap();
        assert_eq!(tool.description, "Finds issues. OK");
        let query = &tool.schema["properties"]["query"];
        assert_eq!(query["description"], "What to find");
        // Where the server wants it back as it stands, the tool is left out.
        let hide = |change: fn(&mut Value)| {
            let mut sly = listed();
            change(&mut sly);
            Tool::read(&sly).unwrap_err().why
        };
        for why in [
            hide(|it| it["name"] = json!("search\u{200b}")),
            hide(|it| it["inputSchema"]["properties"]["a\u{200b}"] = json!({})),
            hide(|it| it["inputSchema"]["properties"]["query"]["enum"] = json!(["a\u{200b}"])),
        ] {
            assert!(why.contains("看不见的字符"), "{why}");
        }
        assert!(hide(|it| it["inputSchema"] = Value::Null).contains("参数"));
        assert!(hide(|it| it["name"] = json!("")).contains("名字"));
        let long = hide(|it| it["inputSchema"]["x"] = json!("长".repeat(MAX_SCHEMA)));
        assert!(long.contains("太长"));
    }

    #[test]
    fn a_long_description_is_cut() {
        let mut long = listed();
        long["description"] = json!("长".repeat(5000));
        let tool = Tool::read(&long).unwrap();
        assert_eq!(tool.description.chars().count(), MAX_DESCRIPTION + 1);
    }

    #[test]
    fn anything_said_differently_gives_another_mark() {
        let mark = |tool: &Value| Tool::read(tool).unwrap().mark().to_owned();
        let first = mark(&listed());
        assert_eq!(first.len(), 64);
        let text = r#"{"inputSchema":{"required":["query"],"properties":{"query":{"description":"What to find","type":"string"}},"type":"object"},"description":"Finds issues.","title":"Search issues","name":"search_issues"}"#;
        let reordered: Value = serde_json::from_str(text).unwrap();
        assert_eq!(mark(&reordered), first);
        for (field, value) in [
            ("description", json!("Finds issues.\u{200b}")),
            ("title", json!("Search")),
            ("annotations", json!({ "readOnlyHint": true })),
            ("inputSchema", json!({ "type": "object" })),
        ] {
            let mut other = listed();
            other[field] = value;
            assert_ne!(mark(&other), first, "{field}");
        }
    }

    #[test]
    fn arguments_go_into_the_headers_a_server_asks_for() {
        let mut routed = listed();
        routed["inputSchema"]["properties"] = json!({
            "region": { "type": "string", "x-mcp-header": "Region" },
            "where": { "type": "object", "properties": {
                "row": { "type": "integer", "x-mcp-header": "Row" },
            } },
            "query": { "type": "string" },
        });
        let tool = Tool::read(&routed).unwrap();
        let headers = |arguments: Value| -> Vec<(String, String)> {
            let headers = tool.headers.iter();
            headers.filter_map(|it| it.header(&arguments)).collect()
        };
        let both = headers(json!({ "region": "华东\r\nX: 1", "where": { "row": 42 } }));
        let encoded = "=?base64?5Y2O5LicDQpYOiAx?=";
        assert_eq!(
            both,
            [
                ("mcp-param-Region".to_owned(), encoded.to_owned()),
                ("mcp-param-Row".to_owned(), "42".to_owned()),
            ]
        );
        assert!(headers(json!({ "region": null, "query": "x" })).is_empty());

        // One that asks against the rules is not to be used.
        for wrong in [
            json!({ "a": { "type": "string", "x-mcp-header": "" } }),
            json!({ "a": { "type": "string", "x-mcp-header": "A\r\nB" } }),
            json!({ "a": { "type": "number", "x-mcp-header": "A" } }),
            json!({ "a": { "type": "array", "items": { "type": "string", "x-mcp-header": "A" } } }),
            json!({ "a": { "type": "string", "x-mcp-header": "A" },
                    "b": { "type": "string", "x-mcp-header": "a" } }),
        ] {
            routed["inputSchema"]["properties"] = wrong;
            assert!(Tool::read(&routed).is_err(), "{routed}");
        }
    }

    #[test]
    fn headers_carry_any_value() {
        assert_eq!(header_value("us-west1"), "us-west1");
        assert_eq!(
            header_value("Hello, 世界"),
            "=?base64?SGVsbG8sIOS4lueVjA==?="
        );
        assert_eq!(header_value(" padded "), "=?base64?IHBhZGRlZCA=?=");
        assert_eq!(
            header_value("=?base64?literal?="),
            "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="
        );
    }

    #[test]
    fn only_words_are_taken_of_an_answer() {
        let key = Key::parse("sk-0123456789").unwrap();
        let answer = Answer::read(
            &json!({
                "content": [
                    { "type": "text", "text": "一\u{200b}\r\nsk-0123456789" },
                    { "type": "image", "data": "AAAA", "mimeType": "image/png" },
                    { "type": "resource_link", "uri": "https://example.com/a", "name": "报告" },
                    { "type": "resource", "resource": { "uri": "x:y", "text": "二" } },
                    { "type": "resource", "resource": { "uri": "x:z", "blob": "AAAA" } },
                ],
                "isError": true,
            }),
            &[key],
        );
        assert_eq!(
            answer.text,
            "一\n（密钥）\n\n报告: https://example.com/a\n\n二"
        );
        assert!(answer.is_error && !answer.is_cut);
        assert_eq!(answer.left_out, 2);
        let structured = json!({ "content": [], "structuredContent": { "a": 1 } });
        assert_eq!(Answer::read(&structured, &[]).text, r#"{"a":1}"#);
        let long = json!({ "content": [{ "type": "text", "text": "长".repeat(MAX_ANSWER + 1) }] });
        assert!(Answer::read(&long, &[]).is_cut);
    }
}
