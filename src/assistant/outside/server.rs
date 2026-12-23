//! The servers the user added, as `state.json` keeps them: where they are,
//! and the tools the user looked at and chose. Never a key.

use kernova_ai::{Address, Key};
use kernova_connect::{Program, Server, Tool, Web, command_line, fingerprint};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A server the user added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct OutsideServer {
    /// What its keys are kept under, for as long as it is there.
    pub id: String,
    /// What the user calls it.
    pub name: String,
    /// Kept, but not used until it is turned on again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_off: bool,
    pub place: Place,
    /// The tools chosen for the assistant.
    pub tools: Vec<ChosenTool>,
}

/// Where a server is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum Place {
    Web {
        address: String,
        /// The header its key goes in, if not the usual one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_header: Option<String>,
        /// Whether the user gave it a key.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        has_key: bool,
    },
    Program {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        env: Vec<(String, String)>,
        /// The names of those of its settings that are keys.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
    },
}

/// A tool as it was when the user chose it, which is how the model is told
/// of it: the server is asked nothing until the user lets it be called.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ChosenTool {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub schema: Value,
    /// It says itself that it deletes or changes things.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub destroys: bool,
    /// [`Tool::mark`]: another one means the server says something else of
    /// it now than what the user read.
    pub mark: String,
    /// The server was found to say something else of it. It is not used
    /// until the user has looked at it again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_changed: bool,
}

impl Default for Place {
    fn default() -> Self {
        Place::Web {
            address: String::new(),
            key_header: None,
            has_key: false,
        }
    }
}

impl From<&Tool> for ChosenTool {
    fn from(tool: &Tool) -> Self {
        ChosenTool {
            name: tool.name.clone(),
            title: tool.title.clone(),
            description: tool.description.clone(),
            schema: tool.schema.clone(),
            destroys: tool.destroys,
            mark: tool.mark().to_owned(),
            has_changed: false,
        }
    }
}

impl OutsideServer {
    /// Whether the assistant may use it.
    pub fn is_on(&self) -> bool {
        !self.is_off && !self.tools.is_empty()
    }

    /// The tools the assistant may use.
    pub fn usable(&self) -> impl Iterator<Item = &ChosenTool> {
        let tools = self.tools.iter().filter(|tool| !tool.has_changed);
        tools.filter(|_| !self.is_off)
    }
}

impl Place {
    /// The names its keys are kept under: an empty one for a service's.
    pub fn key_names(&self) -> Vec<&str> {
        match self {
            Place::Web { has_key: false, .. } => Vec::new(),
            Place::Web { .. } => vec![""],
            Place::Program { keys, .. } => keys.iter().map(String::as_str).collect(),
        }
    }

    /// Leaves out the names of the keys that `keep` does not want.
    pub fn retain_keys(&mut self, keep: impl Fn(&str) -> bool) {
        match self {
            Place::Web { has_key, .. } => *has_key &= keep(""),
            Place::Program { keys, .. } => keys.retain(|name| keep(name)),
        }
    }

    /// What its keys were given for. They are not used for anything else: a
    /// service at another address, or another program.
    pub fn bound_to(&self) -> String {
        match self {
            Place::Web { address, .. } => address.clone(),
            Place::Program { command, args, .. } => {
                let command_line = command_line(command, args);
                format!("{} {}", self.who(), fingerprint(&command_line))
            }
        }
    }

    /// What to connect to; nothing if a key it was given is not there.
    pub fn server(&self, key: impl Fn(&str) -> Option<Key>) -> Option<Server> {
        Some(match self {
            Place::Web {
                address,
                key_header,
                has_key,
            } => Server::Web(Web {
                address: Address::parse_whole(address).ok()?,
                key: match has_key {
                    true => Some(key("")?),
                    false => None,
                },
                key_header: key_header.clone(),
            }),
            Place::Program {
                command,
                args,
                env,
                keys,
            } => {
                let keys = keys.iter().map(|name| Some((name.clone(), key(name)?)));
                Server::Program(Program {
                    command: command.clone(),
                    args: args.clone(),
                    env: env.clone(),
                    keys: keys.collect::<Option<_>>()?,
                })
            }
        })
    }

    /// Who gets what is sent, for the user to read: the host of a service,
    /// or the file name of a program.
    pub fn who(&self) -> String {
        match self {
            Place::Web { address, .. } => match Address::parse_whole(address) {
                Ok(address) => address.server().to_owned(),
                Err(_) => address.clone(),
            },
            Place::Program { command, .. } => {
                let name = command.rsplit(['/', '\\']).next();
                name.unwrap_or(command).chars().take(60).collect()
            }
        }
    }
}
