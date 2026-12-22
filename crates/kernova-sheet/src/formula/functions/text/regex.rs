//! Regular expressions: REGEXTEST, REGEXEXTRACT and REGEXREPLACE.

use super::pcre::translate;
use super::text;
use crate::formula::functions::Args;
use crate::formula::value::{Array, Res};
use crate::{CellError, Value};
use fancy_regex::{Regex, RegexBuilder};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A match and its groups.
type Captures<'t> = fancy_regex::Captures<'t, str>;

/// How often one search may turn back, so that no pattern goes on for
/// ever: Excel's engine has such a limit too.
const MOST_TURNS: usize = 200_000;
/// The longest all searches of one text may take together.
const MOST_TIME: Duration = Duration::from_secs(1);
/// How big a pattern may become when it is worked out.
const MOST_MEMORY: usize = 4 << 20;
/// How many patterns are kept ready.
const KEPT: usize = 64;

/// The pattern, whether case does not matter, and whether the text ends a
/// line.
type Key = (String, bool, bool);

thread_local! {
    static PATTERNS: RefCell<HashMap<Key, Option<Rc<Regex>>>> = RefCell::default();
}

/// A pattern ready for use on a text; `#VALUE!` for one Excel refuses.
fn pattern(pattern: &str, any_case: bool, text: &str) -> Res<Rc<Regex>> {
    let ends_line = text.ends_with('\n');
    let key = (pattern.to_owned(), any_case, ends_line);
    PATTERNS
        .with_borrow_mut(|kept| {
            if let Some(regex) = kept.get(&key) {
                return regex.clone();
            }
            if kept.len() >= KEPT {
                kept.clear();
            }
            let regex = translate(pattern, ends_line)
                .and_then(|pattern| {
                    RegexBuilder::new(&pattern)
                        .case_insensitive(any_case)
                        .backtrack_limit(MOST_TURNS)
                        .delegate_size_limit(MOST_MEMORY)
                        .max_prog_size(MOST_TURNS)
                        .build()
                        .ok()
                })
                .map(Rc::new);
            kept.insert(key, regex.clone());
            regex
        })
        .ok_or(CellError::Value)
}

/// Whether text fits a pattern made ready.
type Fits = Box<dyn Fn(&str) -> bool>;

/// A pattern for XLOOKUP and XMATCH.
pub(in crate::formula::functions) fn fits(sought: &str) -> Res<Fits> {
    let sought = sought.to_owned();
    // An unreadable pattern is an error whatever it is used on.
    pattern(&sought, false, "")?;
    Ok(Box::new(move |text| {
        pattern(&sought, false, text).is_ok_and(|regex| regex.is_match(text).unwrap_or(false))
    }))
}

/// The last argument of all three: 0 or left out for minding case, 1 for
/// not.
fn any_case(a: &Args, i: usize) -> Res<bool> {
    match a.int_or(i, 0.0)? {
        0.0 => Ok(false),
        1.0 => Ok(true),
        _ => Err(CellError::Value),
    }
}

/// Every match in turn, up to `most` of them.
fn matches<'t>(regex: &Regex, text: &'t str, most: usize) -> Res<Vec<Captures<'t>>> {
    let started = Instant::now();
    let mut found: Vec<Captures<'t>> = Vec::new();
    let mut at = 0;
    while found.len() < most && at <= text.len() {
        let captures = regex
            .captures_from_pos(text, at)
            .map_err(|_| CellError::Value)?;
        let Some(captures) = captures else {
            break;
        };
        let Some(whole) = captures.get(0) else {
            break;
        };
        // After a match of nothing the search goes on one character
        // further.
        at = if whole.start() == whole.end() {
            let next = text[whole.end()..].chars().next();
            whole.end() + next.map_or(1, char::len_utf8)
        } else {
            whole.end()
        };
        found.push(captures);
        if started.elapsed() > MOST_TIME {
            return Err(CellError::Value);
        }
    }
    Ok(found)
}

pub(super) fn test(a: &Args) -> Res<Value> {
    let (text, sought) = (a.text(0)?, a.text(1)?);
    let regex = pattern(&sought, any_case(a, 2)?, &text)?;
    let found = regex
        .is_match(text.as_str())
        .map_err(|_| CellError::Value)?;
    Ok(found.into())
}

pub(super) fn extract(a: &Args) -> Res<Array> {
    let (text, sought) = (a.text(0)?, a.text(1)?);
    let mode = a.int_or(2, 0.0)?;
    let regex = pattern(&sought, any_case(a, 3)?, &text)?;
    let most = if mode == 1.0 { usize::MAX } else { 1 };
    let found = matches(&regex, &text, most)?;
    let group = |captures: &Captures, i: usize| -> Value {
        captures.get(i).map_or("", |group| group.as_str()).into()
    };
    let first = found.first().ok_or(CellError::Na)?;
    match mode {
        0.0 => Ok(Array::single(group(first, 0))),
        1.0 => Array::row(found.iter().map(|captures| group(captures, 0)).collect()),
        2.0 if first.len() > 1 => Array::row((1..first.len()).map(|i| group(first, i)).collect()),
        _ => Err(CellError::Value),
    }
}

pub(super) fn replace(a: &Args) -> Res<Value> {
    let (from, sought, with) = (a.text(0)?, a.text(1)?, a.text(2)?);
    let occurrence = a.int_or(3, 0.0)?;
    let regex = pattern(&sought, any_case(a, 4)?, &from)?;
    let most = if occurrence > 0.0 {
        occurrence as usize
    } else {
        usize::MAX
    };
    let found = matches(&regex, &from, most)?;
    // Which of them to replace: all, or one counted from either side.
    let chosen = if occurrence == 0.0 {
        &found[..]
    } else {
        let at = if occurrence > 0.0 {
            Some(occurrence as usize - 1)
        } else {
            found.len().checked_sub(-occurrence as usize)
        };
        match at.and_then(|at| found.get(at..=at)) {
            Some(one) => one,
            None => return Ok(from.into()),
        }
    };
    let with = Replacement::read(&with, &regex)?;
    let mut out = String::with_capacity(from.len());
    let mut at = 0;
    for captures in chosen {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        out.push_str(&from[at..whole.start()]);
        with.write(captures, &mut out);
        at = whole.end();
        if out.len() > 4 * super::MAX_TEXT {
            return Err(CellError::Value);
        }
    }
    out.push_str(&from[at..]);
    text(out)
}

/// The case what follows is to have.
#[derive(Clone, Copy, PartialEq)]
enum Case {
    Kept,
    Upper,
    Lower,
}

enum Piece {
    Text(String),
    Group(usize),
    /// `\U`, `\L` and `\E`: for all that follows.
    All(Case),
    /// `\u` and `\l`: for the next letter.
    Next(Case),
}

/// What a match is replaced with, as PCRE2 reads it: `$1`, `${name}` and
/// `$$`, and with its backslashes `\U$1\E` and `\n`.
struct Replacement(Vec<Piece>);

impl Replacement {
    fn read(text: &str, regex: &Regex) -> Res<Replacement> {
        let mut pieces = Vec::new();
        let mut chars = text.chars().peekable();
        let mut plain = String::new();
        while let Some(c) = chars.next() {
            let piece = match c {
                '$' => {
                    if chars.next_if_eq(&'$').is_some() {
                        plain.push('$');
                        continue;
                    }
                    let braced = chars.next_if_eq(&'{').is_some();
                    let mut name = String::new();
                    let numbered = chars.peek().is_some_and(char::is_ascii_digit);
                    while let Some(c) = chars.next_if(|c| {
                        c.is_ascii_digit() || (!numbered && (c.is_alphanumeric() || *c == '_'))
                    }) {
                        name.push(c);
                    }
                    if braced && chars.next() != Some('}') {
                        return Err(CellError::Value);
                    }
                    Piece::Group(group_of(&name, regex)?)
                }
                '\\' => match chars.next().ok_or(CellError::Value)? {
                    'U' => Piece::All(Case::Upper),
                    'L' => Piece::All(Case::Lower),
                    'E' => Piece::All(Case::Kept),
                    'u' => Piece::Next(Case::Upper),
                    'l' => Piece::Next(Case::Lower),
                    digit @ '0'..='9' => Piece::Group(group_of(&digit.to_string(), regex)?),
                    c => {
                        plain.push(match c {
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            c if c.is_ascii_alphabetic() => return Err(CellError::Value),
                            c => c,
                        });
                        continue;
                    }
                },
                c => {
                    plain.push(c);
                    continue;
                }
            };
            if !plain.is_empty() {
                pieces.push(Piece::Text(std::mem::take(&mut plain)));
            }
            pieces.push(piece);
        }
        pieces.push(Piece::Text(plain));
        Ok(Replacement(pieces))
    }

    fn write(&self, captures: &Captures, out: &mut String) {
        let mut all = Case::Kept;
        let mut next = Case::Kept;
        for piece in &self.0 {
            let part = match piece {
                Piece::Text(text) => text,
                Piece::Group(i) => captures.get(*i).map_or("", |group| group.as_str()),
                Piece::All(case) => {
                    (all, next) = (*case, Case::Kept);
                    continue;
                }
                Piece::Next(case) => {
                    next = *case;
                    continue;
                }
            };
            for c in part.chars() {
                let case = match std::mem::replace(&mut next, Case::Kept) {
                    Case::Kept => all,
                    case => case,
                };
                match case {
                    Case::Kept => out.push(c),
                    Case::Upper => out.extend(c.to_uppercase()),
                    Case::Lower => out.extend(c.to_lowercase()),
                }
            }
        }
    }
}

/// A group by its number or name; `#VALUE!` if the pattern has none such.
fn group_of(name: &str, regex: &Regex) -> Res<usize> {
    let place = match name.parse::<usize>() {
        Ok(n) => Some(n).filter(|n| *n < regex.captures_len()),
        Err(_) => regex
            .capture_names()
            .position(|known| known.is_some_and(|known| known == name)),
    };
    place.ok_or(CellError::Value)
}
