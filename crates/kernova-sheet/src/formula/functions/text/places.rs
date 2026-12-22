//! Places in text: finding and taking parts of it, by characters or by the
//! bytes a Chinese system keeps them in.

use super::width::byte_width;
use super::{MAX_TEXT, text};
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

/// How the places in a text are counted.
#[derive(Clone, Copy)]
pub(super) struct Measure {
    width: fn(char) -> usize,
    /// What half of a character two places wide becomes.
    half: char,
}

/// As Excel counts characters: those outside the basic plane, such as
/// emoji, are two.
pub(super) const UNITS: Measure = Measure {
    width: char::len_utf16,
    half: char::REPLACEMENT_CHARACTER,
};

/// By the bytes of code page 936: a Chinese character is two.
pub(super) const BYTES: Measure = Measure {
    width: byte_width,
    half: ' ',
};

impl Measure {
    pub fn length(self, text: &str) -> usize {
        text.chars().map(self.width).sum()
    }

    /// What lies from one place up to another.
    fn cut(self, text: &str, from: usize, to: usize) -> String {
        let mut out = String::new();
        let mut at = 0;
        for c in text.chars() {
            if at >= to {
                break;
            }
            let end = at + (self.width)(c);
            if from <= at && end <= to {
                out.push(c);
            } else {
                let halves = end.min(to).saturating_sub(at.max(from));
                out.extend(std::iter::repeat_n(self.half, halves));
            }
            at = end;
        }
        out
    }

    /// The character at a place, or the next if that is within one, and
    /// its own place.
    fn from(self, chars: &[char], place: usize) -> (usize, usize) {
        let mut at = 0;
        for (i, c) in chars.iter().enumerate() {
            if at >= place {
                return (i, at);
            }
            at += (self.width)(*c);
        }
        (chars.len(), at)
    }
}

/// How many characters an argument asks for.
fn count(a: &Args, i: usize, default: f64) -> Res<usize> {
    let count = a.int_or(i, default)?;
    if !(0.0..2_147_483_648.0).contains(&count) {
        return Err(CellError::Value);
    }
    Ok(count.min(MAX_TEXT as f64 * 2.0) as usize)
}

/// A place counted from 1 in an argument, counted from 0.
fn start(a: &Args, i: usize) -> Res<usize> {
    let start = a.int(i)?;
    if !(1.0..2_147_483_648.0).contains(&start) {
        return Err(CellError::Value);
    }
    Ok(start as usize - 1)
}

/// LEFT, which unlike MID never cuts an emoji in two.
pub(super) fn left(a: &Args) -> Res<Value> {
    let (from, count) = (a.text(0)?, count(a, 1, 1.0)?);
    Ok(match from.char_indices().nth(count) {
        Some((end, _)) => from[..end].into(),
        None => from.into(),
    })
}

pub(super) fn right(a: &Args) -> Res<Value> {
    let (from, count) = (a.text(0)?, count(a, 1, 1.0)?);
    if count == 0 {
        return Ok("".into());
    }
    Ok(match from.char_indices().nth_back(count - 1) {
        Some((start, _)) => from[start..].into(),
        None => from.into(),
    })
}

pub(super) fn left_bytes(a: &Args) -> Res<Value> {
    let (from, count) = (a.text(0)?, count(a, 1, 1.0)?);
    Ok(BYTES.cut(&from, 0, count).into())
}

pub(super) fn right_bytes(a: &Args) -> Res<Value> {
    let (from, count) = (a.text(0)?, count(a, 1, 1.0)?);
    let length = BYTES.length(&from);
    let skipped = length.saturating_sub(count);
    Ok(BYTES.cut(&from, skipped, length).into())
}

pub(super) fn mid(a: &Args, measure: Measure) -> Res<Value> {
    let (from, start, count) = (a.text(0)?, start(a, 1)?, count(a, 2, 0.0)?);
    Ok(measure.cut(&from, start, start + count).into())
}

pub(super) fn replace(a: &Args, measure: Measure) -> Res<Value> {
    let (from, start, count, new) = (a.text(0)?, start(a, 1)?, a.int(2)?, a.text(3)?);
    if start >= MAX_TEXT || !(0.0..=MAX_TEXT as f64).contains(&count) {
        return Err(CellError::Value);
    }
    let end = start + count as usize;
    let before = measure.cut(&from, 0, start);
    let after = measure.cut(&from, end, usize::MAX);
    text(format!("{before}{new}{after}"))
}

/// FIND and FINDB.
pub(super) fn find(a: &Args, measure: Measure) -> Res<Value> {
    let needle: Vec<char> = a.text(0)?.chars().collect();
    let within = a.text(1)?;
    let start = if a.len() > 2 { start(a, 2)? } else { 0 };
    if start > measure.length(&within) {
        return Err(CellError::Value);
    }
    let within: Vec<char> = within.chars().collect();
    let (first, _) = measure.from(&within, start);
    let found = find_from(&within, &needle, first).ok_or(CellError::Value)?;
    Ok(place_of(&within, found, measure))
}

/// The place of a character, counted from 1.
fn place_of(chars: &[char], at: usize, measure: Measure) -> Value {
    let before: usize = chars[..at].iter().map(|c| (measure.width)(*c)).sum();
    Value::Number((before + 1) as f64)
}

/// Where some characters first stand from a place on. Looks at each
/// character of the text but once (Knuth, Morris and Pratt), however much
/// alike they are.
pub(super) fn find_from(within: &[char], needle: &[char], from: usize) -> Option<usize> {
    let within = within.get(from..)?;
    let Some(first) = needle.first() else {
        return Some(from);
    };
    if needle.len() == 1 {
        return within.iter().position(|c| c == first).map(|at| from + at);
    }
    // For each length matched, how much of it still is when the next
    // character does not fit.
    let mut shorter = vec![0; needle.len()];
    let mut matched = 0;
    for i in 1..needle.len() {
        while matched > 0 && needle[i] != needle[matched] {
            matched = shorter[matched - 1];
        }
        matched += usize::from(needle[i] == needle[matched]);
        shorter[i] = matched;
    }
    matched = 0;
    for (i, c) in within.iter().enumerate() {
        while matched > 0 && *c != needle[matched] {
            matched = shorter[matched - 1];
        }
        matched += usize::from(*c == needle[matched]);
        if matched == needle.len() {
            return Some(from + i + 1 - matched);
        }
    }
    None
}

/// A character without regard to its case.
pub(super) fn fold(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Stands for `?` in a pattern: no character of a text is this one.
const ANY: char = '\u{10ffff}';

/// SEARCH's pattern, in lower case, in pieces between its `*`s.
fn pieces(pattern: &str) -> Vec<Vec<char>> {
    let mut pieces = vec![Vec::new()];
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        let sought = match c {
            '*' => {
                pieces.push(Vec::new());
                continue;
            }
            '?' => ANY,
            // It takes the meaning from any character, and alone at the
            // end stands for nothing.
            '~' => match chars.next() {
                Some(c) => fold(c),
                None => break,
            },
            c => fold(c),
        };
        if let Some(piece) = pieces.last_mut() {
            piece.push(sought);
        }
    }
    pieces
}

/// SEARCH and SEARCHB. The pieces of the pattern are each found as early
/// as can be after the last, so that nothing has to be tried twice.
pub(super) fn search(a: &Args, measure: Measure) -> Res<Value> {
    let pattern = a.text(0)?;
    let within = a.text(1)?;
    let start = if a.len() > 2 { start(a, 2)? } else { 0 };
    // Unlike FIND, not even nothing is found at the end.
    if start >= measure.length(&within) {
        return Err(CellError::Value);
    }
    let within: Vec<char> = within.chars().collect();
    let folded: Vec<char> = within.iter().map(|c| fold(*c)).collect();
    let fits = |at: usize, sought: char| {
        // SEARCHB's `?` is one byte: SEARCHB("?",…) finds where the
        // Chinese ends.
        let any = sought == ANY && (measure.half != ' ' || (measure.width)(within[at]) == 1);
        any || folded[at] == sought
    };
    let (mut from, _) = measure.from(&within, start);
    let mut found = None;
    for piece in pieces(&pattern) {
        let at = if piece.contains(&ANY) {
            let last = within.len().checked_sub(piece.len());
            last.and_then(|last| {
                (from..=last).find(|&at| piece.iter().zip(at..).all(|(c, at)| fits(at, *c)))
            })
        } else {
            find_from(&folded, &piece, from)
        };
        let at = at.ok_or(CellError::Value)?;
        found.get_or_insert(at);
        from = at + piece.len();
    }
    Ok(place_of(&within, found.unwrap_or(0), measure))
}

pub(super) fn substitute(a: &Args) -> Res<Value> {
    let (from, old, new) = (a.text(0)?, a.text(1)?, a.text(2)?);
    if a.len() < 4 {
        if old.is_empty() {
            return Ok(from.into());
        }
        return text(from.replace(&old, &new));
    }
    let instance = a.int(3)?;
    if !(1.0..2_147_483_647.0).contains(&instance) {
        return Err(CellError::Value);
    }
    if old.is_empty() {
        return Ok(from.into());
    }
    // The places counted here may overlap: the third AA of AAAA is its
    // last two letters.
    let step = old.chars().next().map_or(1, char::len_utf8);
    let mut at = 0;
    let mut left = instance as usize;
    while let Some(found) = from[at..].find(&old) {
        let place = at + found;
        left -= 1;
        if left == 0 {
            let (before, after) = (&from[..place], &from[place + old.len()..]);
            return text(format!("{before}{new}{after}"));
        }
        at = place + step;
    }
    Ok(from.into())
}
