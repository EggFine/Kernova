//! The settings of a server as pages on the internet give them, read into
//! the form. It fills in the form and does nothing else.

use super::server::Place;
use kernova_connect::command_line;
use serde_json::{Map, Value};

/// What was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pasted {
    pub name: String,
    pub what: What,
    /// How many servers there were beside this one.
    pub others: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum What {
    Web {
        address: String,
        /// The header its key goes in, and the key.
        key: Option<(Option<String>, String)>,
    },
    Program {
        command: String,
        env: Vec<(String, String)>,
    },
}

impl Default for What {
    fn default() -> Self {
        What::Web {
            address: String::new(),
            key: None,
        }
    }
}

/// Reads the JSON that Claude, Cursor, VS Code and others take: a server by
/// itself, by its name, or in a list of all.
pub(crate) fn read(text: &str) -> Option<Pasted> {
    let text = text.trim();
    // As they are often shown: one entry of a list, without its braces.
    let value: Value = serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&format!("{{{}}}", text.trim_end_matches(','))))
        .ok()?;
    let mut fields = value.as_object()?;
    for list in [
        "mcp",
        "mcpServers",
        "servers",
        "mcp_servers",
        "context_servers",
    ] {
        if let Some(Value::Object(servers)) = fields.get(list) {
            fields = servers;
        }
    }
    if let Some(what) = server(fields) {
        let name = fields.get("name").and_then(Value::as_str);
        return Some(Pasted {
            name: name.unwrap_or_default().to_owned(),
            what,
            others: 0,
        });
    }
    let mut servers = fields
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), server(value.as_object()?)?)));
    let (name, what) = servers.next()?;
    Some(Pasted {
        name,
        what,
        others: servers.count(),
    })
}

fn server(fields: &Map<String, Value>) -> Option<What> {
    let text = |name: &str| fields.get(name).and_then(Value::as_str);
    if let Some(address) = text("url").or(text("serverUrl")).or(text("httpUrl")) {
        return Some(What::Web {
            address: address.trim().to_owned(),
            key: fields.get("headers").and_then(key_in),
        });
    }
    let (command, args) = match fields.get("command")? {
        Value::String(command) => (command.clone(), fields.get("args")),
        Value::Object(command) => (
            command.get("path")?.as_str()?.to_owned(),
            command.get("args"),
        ),
        _ => return None,
    };
    let args: Vec<String> = args
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|arg| arg.as_str().map(str::to_owned))
        .collect();
    let env = fields.get("env").and_then(Value::as_object);
    let env = env.into_iter().flatten().map(|(name, value)| {
        let value = value.as_str().map(str::to_owned);
        (name.clone(), value.unwrap_or_default())
    });
    // Some write the whole line as the command.
    let command = match args.is_empty() {
        true => command,
        false => command_line(&command, &args),
    };
    Some(What::Program {
        command,
        env: env
            .map(|(name, value)| (name, without_example(&value)))
            .collect(),
    })
}

/// The one header a key would be in.
fn key_in(headers: &Value) -> Option<(Option<String>, String)> {
    let headers = headers.as_object()?;
    let (name, value) = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        .or_else(|| headers.iter().next())?;
    let value = value.as_str()?.trim();
    let is_usual = name.eq_ignore_ascii_case("authorization");
    let bearer = value
        .get(..7)
        .filter(|it| it.eq_ignore_ascii_case("bearer "));
    let (header, key) = match (is_usual, bearer) {
        (true, Some(_)) => (None, &value[7..]),
        _ => (Some(name.clone()), value),
    };
    Some((header, without_example(key)))
}

/// A value without what stands there for the reader to put in their own,
/// such as `<YOUR_TOKEN>` or `${input:token}`.
fn without_example(value: &str) -> String {
    let value = value.trim();
    let upper = value.to_ascii_uppercase();
    let is_example = value.starts_with(['<', '$', '{', '['])
        || value.ends_with("...")
        || upper.contains("YOUR")
        || upper.contains("XXX");
    match is_example {
        true => String::new(),
        false => value.to_owned(),
    }
}

/// Whether what a setting is called says that it is a key.
pub(crate) fn is_key_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let words = ["KEY", "TOKEN", "SECRET", "PASSW", "CREDENTIAL", "AUTH"];
    let mut parts = name.split(['_', '-']);
    let is_key = parts.any(|part| part == "PAT" || words.iter().any(|word| part.contains(word)));
    is_key && !name.ends_with("_PATH")
}

/// The line of a program as the form has it.
pub(crate) fn line_of(place: &Place) -> String {
    match place {
        Place::Program { command, args, .. } => command_line(command, args),
        Place::Web { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_pages_give_is_read() {
        let list = r#"{ "mcpServers": { "github": {
            "command": "npx", "args": ["-y", "@a/server-github", "two words"],
            "env": { "GITHUB_TOKEN": "<YOUR_TOKEN>", "GITHUB_HOST": "github.com" }
        }, "other": { "command": "x" } } }"#;
        let pasted = read(list).unwrap();
        assert_eq!((pasted.name.as_str(), pasted.others), ("github", 1));
        let env = [("GITHUB_TOKEN", ""), ("GITHUB_HOST", "github.com")];
        let mut env = env.map(|(name, value)| (name.to_owned(), value.to_owned()));
        let What::Program { command, env: got } = pasted.what else {
            panic!("a program");
        };
        assert_eq!(command, r#"npx -y @a/server-github "two words""#);
        let mut got = got;
        env.sort();
        got.sort();
        assert_eq!(got, env);

        // An entry of a list, and one by itself.
        let entry = r#""linear": { "url": "https://mcp.example.com/mcp" },"#;
        let pasted = read(entry).unwrap();
        assert_eq!(pasted.name, "linear");
        let address = "https://mcp.example.com/mcp".to_owned();
        assert_eq!(pasted.what, What::Web { address, key: None });
        let alone = r#"{ "type": "stdio", "command": "uvx mcp-server-git" }"#;
        let what = What::Program {
            command: "uvx mcp-server-git".into(),
            env: Vec::new(),
        };
        assert_eq!(read(alone).unwrap().what, what);
        for other in ["", "npx -y server", "{}", "[1]", r#"{"a": 1}"#] {
            assert_eq!(read(other), None, "{other}");
        }
    }

    #[test]
    fn the_key_of_a_service_is_found_in_its_header() {
        let key = |headers: &str| {
            let text = format!(r#"{{ "url": "https://a.example/mcp", "headers": {headers} }}"#);
            match read(&text).unwrap().what {
                What::Web { key, .. } => key,
                What::Program { .. } => panic!("a service"),
            }
        };
        let usual = key(r#"{ "Authorization": "Bearer abc123" }"#);
        assert_eq!(usual, Some((None, "abc123".into())));
        let own = key(r#"{ "X-Api-Key": "abc123" }"#);
        assert_eq!(own, Some((Some("X-Api-Key".into()), "abc123".into())));
        let example = key(r#"{ "Authorization": "Bearer ${API_KEY}" }"#);
        assert_eq!(example, Some((None, String::new())));
    }

    #[test]
    fn keys_are_known_by_their_names() {
        for name in [
            "GITHUB_TOKEN",
            "OPENAI_API_KEY",
            "GITHUB_PAT",
            "DB_PASSWORD",
        ] {
            assert!(is_key_name(name), "{name}");
        }
        for name in ["GITHUB_HOST", "KEY_PATH", "LOG_LEVEL", "PATH"] {
            assert!(!is_key_name(name), "{name}");
        }
    }
}
