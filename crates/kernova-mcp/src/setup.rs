//! What to add to an agent so that it starts `kernova mcp`.

use std::path::Path;

/// An agent Kernova can tell the user how to connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    ClaudeCode,
    Codex,
    Antigravity,
}

impl Agent {
    pub const ALL: [Agent; 3] = [Agent::ClaudeCode, Agent::Codex, Agent::Antigravity];

    /// The agent's product name.
    pub fn name(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Antigravity => "Antigravity",
        }
    }

    /// A stable identifier, for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "claude-code",
            Agent::Codex => "codex",
            Agent::Antigravity => "antigravity",
        }
    }

    /// The text that adds Kernova at `program` to the agent: a terminal
    /// command for Claude Code, an entry for the agent's settings file for
    /// the others.
    pub fn config(self, program: &Path) -> String {
        let program = program.to_string_lossy();
        match self {
            Agent::ClaudeCode => format!(
                "claude mcp add kernova -s user -- {} mcp",
                shell_quote(&program)
            ),
            Agent::Codex => format!(
                "[mcp_servers.kernova]\ncommand = {}\nargs = [\"mcp\"]",
                toml_string(&program)
            ),
            Agent::Antigravity => format!(
                "\"kernova\": {{\n  \"command\": {},\n  \"args\": [\"mcp\"]\n}}",
                json_string(&program)
            ),
        }
    }
}

/// A word for the terminal: quoted when it holds anything but plain
/// characters. Windows paths cannot hold `"`, so double quotes always work
/// there; elsewhere single quotes are used, which a shell takes literally.
fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || "/\\:._-+".contains(c));
    if plain {
        word.to_owned()
    } else if cfg!(windows) {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// A TOML string: a literal string, which keeps Windows backslashes as they
/// are, unless the text holds a quote or a line break.
fn toml_string(text: &str) -> String {
    if text.contains(['\'', '\n', '\r']) {
        // TOML's basic strings take the same escapes as JSON's.
        json_string(text)
    } else {
        format!("'{text}'")
    }
}

fn json_string(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configs_name_the_program_and_its_mcp_argument() {
        let program = Path::new(r"C:\Program Files\Kernova\Kernova.exe");
        let claude = Agent::ClaudeCode.config(program);
        let quoted = if cfg!(windows) {
            r#""C:\Program Files\Kernova\Kernova.exe""#
        } else {
            r"'C:\Program Files\Kernova\Kernova.exe'"
        };
        assert_eq!(
            claude,
            format!("claude mcp add kernova -s user -- {quoted} mcp")
        );
        assert_eq!(
            Agent::Codex.config(program),
            "[mcp_servers.kernova]\ncommand = 'C:\\Program Files\\Kernova\\Kernova.exe'\nargs = [\"mcp\"]"
        );
        assert_eq!(
            Agent::Antigravity.config(program),
            "\"kernova\": {\n  \"command\": \"C:\\\\Program Files\\\\Kernova\\\\Kernova.exe\",\n  \"args\": [\"mcp\"]\n}"
        );
    }

    #[test]
    fn the_antigravity_entry_is_valid_json() {
        let program = Path::new("/opt/Kernova \"beta\"/kernova");
        let entry = Agent::Antigravity.config(program);
        let file: serde_json::Value = serde_json::from_str(&format!("{{{entry}}}")).unwrap();
        assert_eq!(file["kernova"]["command"], "/opt/Kernova \"beta\"/kernova");
        assert_eq!(file["kernova"]["args"], serde_json::json!(["mcp"]));
    }

    #[test]
    fn plain_paths_need_no_quotes_and_quotes_are_escaped() {
        assert_eq!(
            shell_quote("/usr/local/bin/kernova"),
            "/usr/local/bin/kernova"
        );
        assert_eq!(toml_string("it's"), "\"it's\"");
        if !cfg!(windows) {
            assert_eq!(shell_quote("/opt/it's/kernova"), r"'/opt/it'\''s/kernova'");
        }
    }
}
