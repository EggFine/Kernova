//! What an agent is called where its name stays in a file: beside its
//! comments and its tracked changes.

use kernova_document::{Moment, Stamp};

/// The assistant in the window, and an agent that gives no name.
pub const ASSISTANT: &str = "AI 助手";

/// The most characters of the name an agent gives.
const LONGEST: usize = 40;

/// The name people know an agent by, from the one it gives when it
/// connects; `None` if it gives none.
pub fn known_name(given: &str) -> Option<String> {
    let given: String = given
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(LONGEST)
        .collect();
    let given = given.trim();
    let plain = given.to_lowercase();
    let known = [
        ("claude-code", "Claude Code"),
        ("claude", "Claude"),
        ("codex", "Codex"),
        ("antigravity", "Antigravity"),
    ];
    let known = known.into_iter().find(|(name, _)| plain.starts_with(name));
    let name = known.map_or(given, |(_, name)| name);
    (!name.is_empty()).then(|| name.to_owned())
}

/// What an agent signs with now.
pub fn stamp(name: &str) -> Stamp {
    let now = jiff::ZonedDateTime::now();
    let offset = now.offset().seconds() / 60;
    let now = Moment::new(now.timestamp().as_second(), offset as i16);
    Stamp::new(name, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_go_by_the_name_people_know() {
        let known = |name| known_name(name).unwrap_or_default();
        assert_eq!(known("claude-code"), "Claude Code");
        assert_eq!(known("codex-mcp-client"), "Codex");
        assert_eq!(known(" Zed "), "Zed");
        assert_eq!(known("two\nlines"), "two lines");
        assert_eq!(known(&"很长".repeat(200)).chars().count(), LONGEST);
        assert_eq!(known_name(" \n"), None);
    }
}
