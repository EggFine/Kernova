//! The user's key to a service.

use std::fmt;

/// The longest key kept: Windows' Credential Manager holds 2560 bytes.
const MAX_KEY: usize = 2048;

/// What a key is shown as, wherever one would be printed.
const HIDDEN: &str = "（密钥）";

/// A key the user got from a service. It goes into the request's header and
/// into the system's credential store, and nowhere else: printing it gives
/// `（密钥）`, and [`Key::scrub`] takes it out of what a service answers.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// A key as pasted: without the spaces, line breaks and quotes around
    /// it. `None` for what cannot be a key, such as an empty text or one
    /// with Chinese in it.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text
            .trim()
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '“' | '”'))
            .trim();
        let is_key = !text.is_empty()
            && text.len() <= MAX_KEY
            && text.bytes().all(|byte| byte.is_ascii_graphic());
        is_key.then(|| Key(text.to_owned()))
    }

    /// The key itself, for the header and the credential store.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Its last four characters, for the user to tell it from another. None
    /// for one so short that they would give much of it away.
    pub fn ending(&self) -> Option<&str> {
        (self.0.len() >= 20).then(|| &self.0[self.0.len() - 4..])
    }

    /// `text` with this key taken out of it, for showing what a service
    /// said.
    pub fn scrub(&self, text: &str) -> String {
        text.replace(&self.0, HIDDEN)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(HIDDEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_key_loses_what_is_around_it() {
        for pasted in [
            "sk-test-1",
            "  sk-test-1\r\n",
            "\"sk-test-1\"",
            "“sk-test-1”",
        ] {
            assert_eq!(Key::parse(pasted).unwrap().expose(), "sk-test-1");
        }
    }

    #[test]
    fn what_cannot_be_a_key_is_refused() {
        for text in ["", "   ", "\"\"", "我的密钥", "sk test", "sk-\n1"] {
            assert_eq!(Key::parse(text), None, "{text:?}");
        }
        assert_eq!(Key::parse(&"k".repeat(MAX_KEY + 1)), None);
    }

    #[test]
    fn a_key_is_never_printed() {
        let key = Key::parse("sk-secret-42").unwrap();
        assert_eq!(format!("{key:?}"), "（密钥）");
        assert_eq!(format!("{:?}", Some(&key)), "Some(（密钥）)");
        assert_eq!(
            key.scrub("Incorrect API key provided: sk-secret-42."),
            "Incorrect API key provided: （密钥）."
        );
    }

    #[test]
    fn only_a_long_key_shows_its_end() {
        let key = Key::parse("sk-test-0123456789abcdef").unwrap();
        assert_eq!(key.ending(), Some("cdef"));
        assert_eq!(Key::parse("ollama").unwrap().ending(), None);
    }
}
