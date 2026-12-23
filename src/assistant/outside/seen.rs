//! Text a model has been given in a conversation, to notice when it hands
//! some of it on to a tool outside.
//!
//! It finds text that is passed on as it was. A model that puts it in other
//! words, or in code, is not found out: what keeps text from leaving is that
//! the user is asked, and shown all of it.

use kernova_connect::words;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// How many characters in a row have to be the same, not counting spaces.
const ALIKE: usize = 20;

/// Where text came from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Origin {
    /// The open file.
    File,
    /// An answer of a server's, by the id it is kept under.
    Server(String),
}

/// What was given to a model, as marks of every [`ALIKE`] characters in a
/// row, by where it came from.
#[derive(Default)]
pub(crate) struct Seen(HashMap<Origin, HashSet<u64>>);

impl Seen {
    /// Takes in what a model is given: JSON, or else plain text.
    pub fn add(&mut self, origin: Origin, given: &str) {
        let marks = self.0.entry(origin).or_default();
        let texts = match serde_json::from_str::<Value>(given) {
            Ok(value) => texts(&value),
            Err(_) => vec![plain(given)],
        };
        for text in texts {
            marks.extend(rows(&text));
        }
    }

    /// Takes in words of a server's.
    pub fn add_words(&mut self, origin: Origin, given: &str) {
        self.add(origin.clone(), given);
        // JSON too may be passed on as it stands.
        let marks = self.0.entry(origin).or_default();
        marks.extend(rows(&plain(given)));
    }

    /// How many characters of `arguments` came from each origin, but for
    /// those that go back to where they came from.
    pub fn found_in(&self, arguments: &Value, server: &str) -> Vec<(Origin, usize)> {
        let texts = texts(arguments);
        let mut found: Vec<(Origin, usize)> = self
            .0
            .iter()
            .filter(|(origin, _)| **origin != Origin::Server(server.to_owned()))
            .filter_map(|(origin, marks)| {
                let alike = texts.iter().map(|text| alike(text, marks));
                let alike = alike.max().filter(|alike| *alike > 0)?;
                Some((origin.clone(), alike))
            })
            .collect();
        // The file first, and then what there is most of.
        found.sort_by_key(|(origin, alike)| (*origin != Origin::File, usize::MAX - alike));
        found
    }
}

/// The characters to compare: without spaces and what nobody sees, and
/// capitals as small letters.
fn plain(text: &str) -> Vec<char> {
    let seen = text
        .chars()
        .filter(|c| !c.is_whitespace() && !words::is_hidden(*c));
    seen.flat_map(char::to_lowercase).collect()
}

/// The words and numbers in a JSON value, in a row: all of them, and those
/// under each name, since a list of short ones, such as the cells of a
/// column, is known by what stands together.
fn texts(value: &Value) -> Vec<Vec<char>> {
    fn collect<'a>(
        value: &'a Value,
        name: &'a str,
        all: &mut Vec<char>,
        named: &mut BTreeMap<&'a str, Vec<char>>,
    ) {
        let said = match value {
            Value::String(text) => plain(text),
            Value::Number(number) => plain(&number.to_string()),
            Value::Array(items) => {
                for item in items {
                    collect(item, name, all, named);
                }
                return;
            }
            Value::Object(fields) => {
                for (name, value) in fields {
                    collect(value, name, all, named);
                }
                return;
            }
            Value::Null | Value::Bool(_) => return,
        };
        all.extend(&said);
        named.entry(name).or_default().extend(said);
    }
    let (mut all, mut named) = (Vec::new(), BTreeMap::new());
    collect(value, "", &mut all, &mut named);
    let mut texts: Vec<Vec<char>> = named.into_values().collect();
    texts.push(all);
    texts
}

/// A mark for each [`ALIKE`] characters in a row: a rolling hash.
fn rows(text: &[char]) -> impl Iterator<Item = u64> {
    const BASE: u64 = 0x0100_0000_01b3;
    let first = (1..ALIKE).fold(1u64, |power, _| power.wrapping_mul(BASE));
    let mut mark = 0u64;
    text.iter().enumerate().filter_map(move |(at, c)| {
        if at >= ALIKE {
            let gone = u64::from(text[at - ALIKE]) + 1;
            mark = mark.wrapping_sub(gone.wrapping_mul(first));
        }
        mark = mark.wrapping_mul(BASE).wrapping_add(u64::from(*c) + 1);
        // Spread out, as the last bits of it say little.
        (at + 1 >= ALIKE).then_some(mark ^ (mark >> 29))
    })
}

/// How many characters of `text` are in rows with these marks.
fn alike(text: &[char], marks: &HashSet<u64>) -> usize {
    let (mut alike, mut end) = (0, 0);
    for (start, mark) in rows(text).enumerate() {
        if marks.contains(&mark) {
            alike += start + ALIKE - end.max(start);
            end = start + ALIKE;
        }
    }
    alike
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TEXT: &str =
        "本协议自双方签字之日起生效，有效期三年，任何一方可以提前三十天书面通知对方终止。";

    fn seen() -> Seen {
        let mut seen = Seen::default();
        let paragraphs = json!([
            { "id": "b1", "style": "Heading 1", "text": "合同" },
            { "id": "b2", "style": "Normal", "text": TEXT },
        ]);
        seen.add(
            Origin::File,
            &json!({ "paragraphs": paragraphs }).to_string(),
        );
        seen.add_words(
            Origin::Server("7".into()),
            "The forecast for tomorrow is rain and wind.",
        );
        seen
    }

    #[test]
    fn text_passed_on_is_counted() {
        let seen = seen();
        let count = TEXT.chars().count();
        let all = json!({ "query": TEXT });
        assert_eq!(seen.found_in(&all, "1"), [(Origin::File, count)]);
        // Wrapped, spaced and with more around it.
        let spaced = TEXT.replace('，', "，\n  ");
        let more = json!({ "to": ["a@b.c"], "body": { "text": format!("请看：{spaced}谢谢") } });
        assert_eq!(seen.found_in(&more, "1"), [(Origin::File, count)]);
        // A part of it, and a part too short to say so.
        let part: String = TEXT.chars().take(25).collect();
        assert_eq!(seen.found_in(&json!([part]), "1"), [(Origin::File, 25)]);
        let short: String = TEXT.chars().take(19).collect();
        assert!(seen.found_in(&json!([short, "合同"]), "1").is_empty());
        // Something hidden between the letters does not hide the text.
        let hidden: String = TEXT.chars().flat_map(|c| [c, '\u{200b}']).collect();
        assert_eq!(seen.found_in(&json!(hidden), "1"), [(Origin::File, count)]);
    }

    #[test]
    fn what_a_server_said_may_go_back_to_it() {
        let seen = seen();
        let passed_on = json!({ "note": "the forecast for tomorrow is RAIN" });
        let from = Origin::Server("7".into());
        assert_eq!(seen.found_in(&passed_on, "1"), [(from.clone(), 28)]);
        assert!(seen.found_in(&passed_on, "7").is_empty());
        let both = json!({ "a": TEXT, "b": passed_on });
        let origins: Vec<Origin> = seen
            .found_in(&both, "1")
            .into_iter()
            .map(|it| it.0)
            .collect();
        assert_eq!(origins, [Origin::File, from]);
    }

    /// Short cells in a row are known by what stands together.
    #[test]
    fn a_list_passed_on_is_found() {
        let mut seen = Seen::default();
        let cells = json!({ "values": [["张三", 13800138000u64], ["李四", 13900139000u64]] });
        seen.add(Origin::File, &cells.to_string());
        let rows = json!([
            { "name": "张三", "phone": 13800138000u64 },
            { "name": "李四", "phone": "13900139000" },
        ]);
        let found = seen.found_in(&json!({ "rows": rows }), "1");
        assert_eq!(found, [(Origin::File, 26)]);
    }
}
