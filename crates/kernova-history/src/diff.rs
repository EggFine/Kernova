//! What differs between two versions of a text, for edits that give the whole
//! text anew, as an AI rewriting it does. What stayed the same is left
//! alone, so that a cursor in it, a comment on it or someone else's change
//! to it stays where it is.

use std::ops::Range;

/// Texts whose differing parts have more pieces than this, multiplied, are
/// not compared piece by piece: the part is replaced whole.
const MOST_COMPARED: usize = 1 << 20;

/// The parts of `old` that are replaced, each with the part of `new` that
/// takes its place, in order. The text between them is the same.
pub fn text_changes(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    if old == new {
        return Vec::new();
    }
    let (a, b) = (pieces(old), pieces(new));
    let same = |pair: &(&&str, &&str)| pair.0 == pair.1;
    let prefix = a.iter().zip(&b).take_while(same).count();
    let (a_rest, b_rest) = (&a[prefix..], &b[prefix..]);
    let suffix = a_rest.iter().rev().zip(b_rest.iter().rev());
    let suffix = suffix.take_while(same).count();
    let a_middle = &a_rest[..a_rest.len() - suffix];
    let b_middle = &b_rest[..b_rest.len() - suffix];

    let len = |pieces: &[&str]| pieces.iter().map(|piece| piece.len()).sum::<usize>();
    let mut changes = match a_middle.len().saturating_mul(b_middle.len()) <= MOST_COMPARED {
        true => piece_changes(a_middle, b_middle),
        false => vec![(0..len(a_middle), 0..len(b_middle))],
    };
    let start = len(&a[..prefix]);
    drop_chance_matches(&mut changes);
    for (removed, added) in &mut changes {
        *removed = removed.start + start..removed.end + start;
        *added = added.start + start..added.end + start;
        without_what_stays(old, new, removed, added);
    }
    changes
}

/// The parts of `old` that `new` has kept, each with where it is in `new`.
pub fn kept_text(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let mut kept = Vec::new();
    let (mut from, mut to) = (0, 0);
    let end = (old.len()..old.len(), new.len()..new.len());
    for (removed, added) in text_changes(old, new).into_iter().chain([end]) {
        if from < removed.start {
            kept.push((from..removed.start, to..added.start));
        }
        (from, to) = (removed.end, added.end);
    }
    kept
}

/// Letters typed into a word, or taken out of it, are just those letters
/// and not another word.
fn without_what_stays(old: &str, new: &str, removed: &mut Range<usize>, added: &mut Range<usize>) {
    let same = |pair: &(char, char)| pair.0 == pair.1;
    let len = |pairs: &mut dyn Iterator<Item = (char, char)>| {
        let same = pairs.take_while(same);
        same.map(|(c, _)| c.len_utf8()).sum::<usize>()
    };
    let (a, b) = (&old[removed.clone()], &new[added.clone()]);
    let start = len(&mut a.chars().zip(b.chars()));
    let (a, b) = (&a[start..], &b[start..]);
    let end = len(&mut a.chars().rev().zip(b.chars().rev()));
    if end == a.len().min(b.len()) {
        *removed = removed.start + start..removed.end - end;
        *added = added.start + start..added.end - end;
    }
}

/// Cuts text into words, and what is not one into characters. Each
/// character of Chinese and Japanese is a piece of its own.
fn pieces(text: &str) -> Vec<&str> {
    let is_word = |c: char| {
        c.is_alphanumeric()
            && !matches!(u32::from(c), 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0x20000..)
    };
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek();
        if !is_word(c) || next.is_none_or(|(_, next)| !is_word(*next)) {
            let end = at + c.len_utf8();
            pieces.push(&text[start..end]);
            start = end;
        }
    }
    pieces
}

/// The changes between two lists of pieces that keep as many as can be, in
/// bytes of the texts they make up.
fn piece_changes(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    // `longest[i][j]`: the most pieces `a[i..]` and `b[j..]` have in common.
    let width = b.len() + 1;
    let mut longest = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i * width + j] = match a[i] == b[j] {
                true => longest[(i + 1) * width + j + 1] + 1,
                false => longest[(i + 1) * width + j].max(longest[i * width + j + 1]),
            };
        }
    }
    let mut changes: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    // Where the pieces start, in bytes.
    let (mut at_a, mut at_b) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (at_a, at_b) = (at_a + a[i].len(), at_b + b[j].len());
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let (from_a, from_b) = (at_a, at_b);
        while (i < a.len() || j < b.len()) && !(i < a.len() && j < b.len() && a[i] == b[j]) {
            let takes_a = j == b.len()
                || i < a.len() && longest[(i + 1) * width + j] >= longest[i * width + j + 1];
            if takes_a {
                at_a += a[i].len();
                i += 1;
            } else {
                at_b += b[j].len();
                j += 1;
            }
        }
        changes.push((from_a..at_a, from_b..at_b));
    }
    changes
}

/// Joins changes over text between them that is shorter than what changed
/// on either side of it: a word or two that a sentence written anew happens
/// to share with the old one did not stay.
fn drop_chance_matches(changes: &mut Vec<(Range<usize>, Range<usize>)>) {
    let size = |(removed, added): &(Range<usize>, Range<usize>)| removed.len().max(added.len());
    let mut joined: Vec<(Range<usize>, Range<usize>)> = Vec::with_capacity(changes.len());
    for change in changes.drain(..) {
        let mut change = change;
        while let Some(last) = joined.last() {
            let kept = change.0.start - last.0.end;
            if kept >= size(last) || kept >= size(&change) {
                break;
            }
            change = (last.0.start..change.0.end, last.1.start..change.1.end);
            joined.pop();
        }
        joined.push(change);
    }
    *changes = joined;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The changes as (removed, added) texts.
    fn changed<'a>(old: &'a str, new: &'a str) -> Vec<(&'a str, &'a str)> {
        let changes = text_changes(old, new).into_iter();
        changes.map(|(a, b)| (&old[a], &new[b])).collect()
    }

    #[test]
    fn only_what_changed_is_replaced() {
        assert_eq!(changed("same", "same"), []);
        assert_eq!(changed("", "new"), [("", "new")]);
        assert_eq!(changed("one two three", "one 2 three"), [("two", "2")]);
        assert_eq!(
            changed(
                "The quick brown fox jumps over the lazy dog",
                "The slow brown fox jumped over the lazy cat"
            ),
            [("quick", "slow"), ("jumps", "jumped"), ("dog", "cat")]
        );
        assert_eq!(
            changed("今天天气很好，我们去公园。", "今天天气不错，我们去公园吧。"),
            [("很好", "不错"), ("", "吧")]
        );
        assert_eq!(changed("jumps", "jumped"), [("jumps", "jumped")]);
        assert_eq!(changed("好好好", "好好"), [("好", "")]);
        assert_eq!(changed("jump", "jumps"), [("", "s")]);
        assert_eq!(changed("jumped", "jued"), [("mp", "")]);
        // Sentences with nothing but a stray word in common.
        assert_eq!(
            changed("alpha beta of gamma delta", "epsilon zeta of eta theta"),
            [("alpha beta of gamma delta", "epsilon zeta of eta theta")]
        );
    }

    #[test]
    fn long_texts_are_replaced_whole_and_quickly() {
        let old: String = (0..3000).map(|i| format!("w{i} ")).collect();
        let new: String = (0..3000).map(|i| format!("v{i} ")).collect();
        assert_eq!(text_changes(&old, &new).len(), 1);
    }
}
