//! Comments in plain text, each on a place: a cell of a sheet, a shape of a
//! slide.

use crate::Stamp;
use kernova_history::{Met, Priority, Side};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::str::FromStr;

/// Names a comment. Office files name theirs the same way, and one keeps its
/// name wherever it is saved.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommentId(pub u128);

impl CommentId {
    /// An id no other comment has.
    #[expect(clippy::new_without_default, reason = "each one is different")]
    pub fn new() -> Self {
        // Each state has keys of its own, from what the system has that
        // nobody can tell.
        let half = || u128::from(RandomState::new().build_hasher().finish());
        let bits = half() << 64 | half();
        // As every other such id that is made at random says it is.
        let version = bits & !(0xF << 76) | 0x4 << 76;
        CommentId(version & !(0x3 << 62) | 0x2 << 62)
    }
}

/// As Office files write it: `{6B29FC40-CA47-1067-B31D-00DD010662DA}`.
impl fmt::Display for CommentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let part = |from: u32, digits: u32| (self.0 >> (from * 4)) & ((1 << (digits * 4)) - 1);
        write!(
            f,
            "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
            part(24, 8),
            part(20, 4),
            part(16, 4),
            part(12, 4),
            part(0, 12)
        )
    }
}

impl fmt::Debug for CommentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// Text that names no comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidCommentId;

impl fmt::Display for InvalidCommentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not the id of a comment")
    }
}

impl std::error::Error for InvalidCommentId {}

impl FromStr for CommentId {
    type Err = InvalidCommentId;

    fn from_str(text: &str) -> Result<Self, InvalidCommentId> {
        let text = text.trim();
        let inner = text
            .strip_prefix('{')
            .and_then(|text| text.strip_suffix('}'));
        let digits: String = inner.unwrap_or(text).split('-').collect();
        let is_hex = digits.len() == 32 && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        let bits = u128::from_str_radix(&digits, 16).ok().filter(|_| is_hex);
        bits.map(CommentId).ok_or(InvalidCommentId)
    }
}

impl Serialize for CommentId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CommentId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(D::Error::custom)
    }
}

/// What someone said about something, or in reply to that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment<P> {
    /// What it is on.
    pub on: P,
    #[serde(flatten)]
    pub by: Stamp,
    pub text: String,
    /// The comment that starts the thread, if this one does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<CommentId>,
    /// How many comments the thread had when this was put in: they are in
    /// this order, and those of two who wrote at once in that of their time.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub number: u32,
    /// Whether the thread is resolved. It is said of its first comment.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

impl<P> Comment<P> {
    pub fn new(on: P, by: Stamp, text: impl Into<String>) -> Self {
        Comment {
            on,
            by,
            text: text.into(),
            reply_to: None,
            number: 0,
            done: false,
        }
    }

    /// What those of a thread are in the order of.
    fn order(&self, id: CommentId) -> (bool, u32, i64, CommentId) {
        let since = self
            .by
            .at
            .map_or(0, |at| at.universal().unwrap_or(at).clock);
        (self.reply_to.is_some(), self.number, since, id)
    }
}

impl<P: Clone + PartialEq> Comment<P> {
    /// What two who changed it at once make of it: each setting that only
    /// one of them changed is as they left it.
    fn merged(&self, a: &Self, b: &Self, wins: Side) -> Self {
        fn pick<T: Clone + PartialEq>(old: &T, a: &T, b: &T, wins: Side) -> T {
            match wins {
                _ if a == old => b.clone(),
                _ if b == old => a.clone(),
                Side::A => a.clone(),
                Side::B => b.clone(),
            }
        }
        Comment {
            on: pick(&self.on, &a.on, &b.on, wins),
            by: pick(&self.by, &a.by, &b.by, wins),
            text: pick(&self.text, &a.text, &b.text, wins),
            reply_to: pick(&self.reply_to, &a.reply_to, &b.reply_to, wins),
            number: pick(&self.number, &a.number, &b.number, wins),
            done: pick(&self.done, &a.done, &b.done, wins),
        }
    }
}

/// A comment and the replies to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread<'a, P> {
    pub id: CommentId,
    pub first: &'a Comment<P>,
    pub replies: Vec<(CommentId, &'a Comment<P>)>,
}

impl<P> Thread<'_, P> {
    /// How many comments it has, to number the next.
    pub fn next_number(&self) -> u32 {
        let last = self.replies.iter().map(|(_, reply)| reply.number).max();
        last.unwrap_or(0).max(self.first.number) + 1
    }

    /// The ids of its comments, the first one first.
    pub fn ids(&self) -> impl Iterator<Item = CommentId> + '_ {
        let replies = self.replies.iter().map(|(id, _)| *id);
        std::iter::once(self.id).chain(replies)
    }
}

/// The threads that comments make, in the order they were started. A reply
/// to one that is not there starts one.
pub fn threads<P>(comments: &BTreeMap<CommentId, Comment<P>>) -> Vec<Thread<'_, P>> {
    let first_of = |id: CommentId, comment: &Comment<P>| match comment.reply_to {
        Some(first) if comments.contains_key(&first) => first,
        _ => id,
    };
    let mut threads: Vec<Thread<'_, P>> = Vec::new();
    let mut places: HashMap<CommentId, usize> = HashMap::new();
    let is_first = |(id, comment): &(&CommentId, &Comment<P>)| first_of(**id, comment) == **id;
    let mut firsts: Vec<_> = comments.iter().filter(is_first).collect();
    firsts.sort_by_key(|(id, comment)| {
        let (_, _, since, id) = comment.order(**id);
        (since, id)
    });
    for (id, first) in firsts {
        places.insert(*id, threads.len());
        threads.push(Thread {
            id: *id,
            first,
            replies: Vec::new(),
        });
    }
    for (id, comment) in comments {
        let first = first_of(*id, comment);
        if let Some(place) = places.get(&first).filter(|_| first != *id) {
            threads[*place].replies.push((*id, comment));
        }
    }
    for thread in &mut threads {
        thread.replies.sort_by_key(|(id, reply)| reply.order(*id));
    }
    threads
}

/// A comment put in, changed or taken out: how it was and how it is, `None`
/// where it is not there.
///
/// Of a thread that goes, the replies go before the comment they are to.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentChange<P> {
    pub id: CommentId,
    pub old: Option<Box<Comment<P>>>,
    pub new: Option<Box<Comment<P>>>,
}

impl<P: Clone + PartialEq> CommentChange<P> {
    fn new(id: CommentId, old: &Option<Box<Comment<P>>>, new: Option<&Comment<P>>) -> Self {
        CommentChange {
            id,
            old: old.clone(),
            new: new.cloned().map(Box::new),
        }
    }

    pub fn inverted(&self) -> Self {
        CommentChange {
            id: self.id,
            old: self.new.clone(),
            new: self.old.clone(),
        }
    }

    /// Whether it puts in or changes a reply to a comment.
    fn replies_to(&self, id: CommentId) -> bool {
        let new = self.new.as_ref();
        new.is_some_and(|new| new.reply_to == Some(id))
    }

    /// Two that are made at once, each as it is after the other.
    ///
    /// Who takes a thread out takes the replies out that another writes
    /// meanwhile. Two who change different settings of one comment both
    /// have theirs.
    pub fn meet(&self, other: &Self, priority: Priority) -> Met<Self> {
        if self.id != other.id {
            // The reply goes, and then what it is to.
            let goes = |reply: &Self| CommentChange::new(reply.id, &reply.new, None);
            if self.new.is_none() && other.replies_to(self.id) {
                return Met {
                    a: vec![goes(other), self.clone()],
                    b: Vec::new(),
                    lost: (false, true),
                };
            }
            if other.new.is_none() && self.replies_to(other.id) {
                return Met {
                    a: Vec::new(),
                    b: vec![goes(self), other.clone()],
                    lost: (true, false),
                };
            }
            return Met::both(self.clone(), other.clone());
        }
        match (&self.old, &self.new, &other.new) {
            (_, None, None) => Met::new([], []),
            (_, None, Some(_)) => Met {
                a: vec![CommentChange::new(self.id, &other.new, None)],
                b: Vec::new(),
                lost: (false, true),
            },
            (_, Some(_), None) => Met {
                a: Vec::new(),
                b: vec![CommentChange::new(self.id, &self.new, None)],
                lost: (true, false),
            },
            (Some(old), Some(a), Some(b)) => {
                let merged = old.merged(a, b, priority.wins);
                let after = |there: &Option<Box<Comment<P>>>| {
                    let change = CommentChange::new(self.id, there, Some(&merged));
                    let change = (change.old != change.new).then_some(change);
                    change.into_iter().collect::<Vec<_>>()
                };
                // What one changed is as they left it, if the other did not.
                let holds = |own: &Comment<P>, side: Side| old.merged(own, &merged, side) == merged;
                Met {
                    a: after(&other.new),
                    b: after(&self.new),
                    lost: (!holds(a, Side::A), !holds(b, Side::A)),
                }
            }
            (None, Some(a), Some(b)) => Met::one_of(
                CommentChange::new(self.id, &other.new, Some(a)),
                CommentChange::new(self.id, &self.new, Some(b)),
                a == b,
                priority,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Moment;

    type Comments = BTreeMap<CommentId, Comment<u8>>;

    fn by(name: &str, seconds: i64) -> Stamp {
        Stamp::new(name, Moment::new(seconds, 0))
    }

    #[test]
    fn an_id_is_written_as_office_files_do() {
        let text = "{6B29FC40-CA47-4067-B31D-00DD010662DA}";
        let id: CommentId = text.parse().unwrap();
        assert_eq!(id.to_string(), text);
        assert_eq!(text[1..37].to_lowercase().parse(), Ok(id));
        assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{text}\""));
        for wrong in ["", "{}", "6B29FC40", "+B29FC40-CA47-4067-B31D-00DD010662DA"] {
            assert!(wrong.parse::<CommentId>().is_err(), "{wrong}");
        }
        let (one, two) = (CommentId::new(), CommentId::new());
        assert_ne!(one, two);
        assert_eq!(one.to_string().chars().nth(15), Some('4'));
        assert_eq!(one.to_string().parse(), Ok(one));
    }

    #[test]
    fn replies_are_in_the_order_they_were_written() {
        let id = CommentId;
        let mut comments = Comments::new();
        let mut put = |at: u128, seconds: i64, reply_to: Option<u128>, number: u32| {
            let comment = Comment {
                reply_to: reply_to.map(id),
                number,
                ..Comment::new(1, by("Ada", seconds), at.to_string())
            };
            comments.insert(id(at), comment);
        };
        put(9, 50, None, 0);
        put(1, 90, Some(9), 2);
        put(2, 70, Some(9), 1);
        put(3, 80, Some(9), 2);
        put(4, 40, None, 0);
        // What it was to is gone.
        put(5, 45, Some(6), 1);
        let threads = threads(&comments);
        let ids: Vec<Vec<u128>> = threads
            .iter()
            .map(|thread| thread.ids().map(|id| id.0).collect())
            .collect();
        assert_eq!(ids, [vec![4], vec![5], vec![9, 2, 3, 1]]);
        assert_eq!(threads[2].next_number(), 3);
    }

    fn make(comments: &mut Comments, change: &CommentChange<u8>) {
        assert_eq!(
            comments.get(&change.id),
            change.old.as_deref(),
            "{change:?}"
        );
        match &change.new {
            Some(new) => comments.insert(change.id, (**new).clone()),
            None => comments.remove(&change.id),
        };
    }

    /// Whatever two do at once, both orders lead to the same, and no reply
    /// is left without what it is to.
    #[test]
    fn two_changes_meet_in_either_order() {
        let thread = |text: &str, reply_to| Comment {
            reply_to,
            ..Comment::new(1, by("Ada", 0), text)
        };
        let id = CommentId;
        let start = Comments::from([
            (id(1), thread("first", None)),
            (id(2), thread("reply", Some(id(1)))),
        ]);
        let change = |of: u128, f: &dyn Fn(&mut Comment<u8>)| {
            let old = start.get(&id(of)).cloned().map(Box::new);
            let mut new = old.clone().unwrap();
            f(&mut new);
            CommentChange {
                id: id(of),
                old,
                new: Some(new),
            }
        };
        let gone = |of: u128| CommentChange {
            new: None,
            ..change(of, &|_| {})
        };
        let new = |of: u128, reply_to: Option<u128>, text: &str| CommentChange {
            id: id(of),
            old: None,
            new: Some(Box::new(thread(text, reply_to.map(id)))),
        };
        let changes = [
            vec![change(1, &|first| first.done = true)],
            vec![change(1, &|first| first.text = "again".into())],
            vec![change(1, &|first| first.text = "anew".into())],
            vec![change(2, &|reply| reply.text = "other".into())],
            vec![gone(2)],
            vec![gone(2), gone(1)],
            vec![new(3, Some(1), "three")],
            vec![new(4, Some(1), "four")],
            vec![new(5, None, "five")],
        ];
        for (a, b) in changes
            .iter()
            .flat_map(|a| changes.iter().map(move |b| (a, b)))
        {
            for (left, wins) in [(Side::A, Side::B), (Side::B, Side::A)] {
                let priority = Priority { left, wins };
                let (mut one, mut two) = (start.clone(), start.clone());
                // Each of the one past all of the other.
                let mut a_after = Vec::new();
                let mut b_after = b.clone();
                for step in a {
                    let mut now = vec![step.clone()];
                    let mut past = Vec::new();
                    for other in b_after {
                        let mut others = vec![other];
                        let mut next = Vec::new();
                        for step in now {
                            let mut left = Vec::new();
                            for other in others {
                                let met = step.meet(&other, priority);
                                next.extend(met.a);
                                left.extend(met.b);
                            }
                            others = left;
                        }
                        now = next;
                        past.extend(others);
                    }
                    a_after.extend(now);
                    b_after = past;
                }
                a.iter().chain(&b_after).for_each(|c| make(&mut one, c));
                b.iter().chain(&a_after).for_each(|c| make(&mut two, c));
                assert_eq!(one, two, "{a:?}\n{b:?}");
                let is_there = |c: &Comment<u8>| c.reply_to.is_none_or(|to| one.contains_key(&to));
                assert!(one.values().all(is_there), "{a:?}\n{b:?}");
            }
        }
    }

    #[test]
    fn two_who_change_different_settings_both_have_theirs() {
        let old = Comment::new(1, by("Ada", 0), "old");
        let with = |f: fn(&mut Comment<u8>)| {
            let mut new = old.clone();
            f(&mut new);
            CommentChange {
                id: CommentId(1),
                old: Some(Box::new(old.clone())),
                new: Some(Box::new(new)),
            }
        };
        let priority = Priority {
            left: Side::A,
            wins: Side::B,
        };
        let (done, text) = (
            with(|comment| comment.done = true),
            with(|comment| comment.text = "new".into()),
        );
        let met = done.meet(&text, priority);
        assert_eq!(met.lost, (false, false));
        let new = met.a[0].new.as_ref().unwrap();
        assert!(new.done && new.text == "new");
        let other = with(|comment| comment.text = "other".into());
        let met = text.meet(&other, priority);
        assert_eq!((met.lost, met.a.len()), ((true, false), 0));
    }
}
