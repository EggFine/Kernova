//! The marks in the body that say what the comments are on.
//!
//! As long as a comment is on the same text its marks stay where they are,
//! like anything else between the letters. One that is on other text now, or
//! is new, gets new marks around that. The old ones are taken out of the
//! finished part, wherever they are.

use super::props::{FileIds, MOVE, NO_NUMBER, made};
use super::weave::At;
use crate::export::comments::write_reference;
use crate::vocab::{COMMENT_REFERENCE, is_change};
use kernova_document::{Paragraph, StoryId};
use kernova_ooxml::tree::{Edit, Elem, Item, Scope};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// A comment with its replies, as the file has it and as it is now.
#[derive(Clone, Debug, Default)]
pub(super) struct Thread {
    /// The numbers its comments had in the file, the first one first.
    pub was: Vec<String>,
    /// Those they are to have.
    pub now: Vec<String>,
}

/// The marks that go into a text and those that go out of it.
#[derive(Default)]
pub(super) struct NewMarks {
    /// What goes before a letter, and what goes after one.
    pub before: HashMap<At, Vec<Elem>>,
    pub after: HashMap<At, Vec<Elem>>,
    /// The numbers of the comments whose other marks go.
    pub gone: HashSet<String>,
}

/// The first and the last letter that each comment is on. The end of a
/// paragraph stands for one without text.
pub(super) fn on<'p>(
    paragraphs: impl Iterator<Item = (usize, &'p Paragraph)>,
) -> HashMap<StoryId, (At, At)> {
    let mut found: HashMap<StoryId, (At, At)> = HashMap::new();
    let mut note = |id: StoryId, first: At, last: At| {
        found.entry(id).or_insert((first, last)).1 = last;
    };
    for (place, paragraph) in paragraphs {
        if !paragraph.has_comments() {
            continue;
        }
        let mut letter = 0;
        for run in &paragraph.runs {
            let count = run.text.chars().count();
            if count > 0 {
                for id in run.props.comments.iter() {
                    note(id, (place, letter), (place, letter + count - 1));
                }
            }
            letter += count;
        }
        for id in paragraph.comments.iter() {
            note(id, (place, 0), (place, letter));
        }
    }
    found
}

/// Tells a mark that was just made from those that were there.
const NEW: &str = "new";

impl NewMarks {
    /// Marks the letters from the first to the last for comments.
    pub fn add(
        &mut self,
        scope: &Arc<Scope>,
        ids: &[String],
        (first, last): (At, At),
        styles: &FileIds,
    ) {
        let range =
            |name: &str, id: &String| Elem::new(scope, name).with("w:id", id).with(NEW, "1");
        let starts = ids.iter().map(|id| range("w:commentRangeStart", id));
        self.before.entry(first).or_default().extend(starts);
        let after = self.after.entry(last).or_default();
        for id in ids {
            after.push(range("w:commentRangeEnd", id));
            let mut run = made(scope, "w:r", |w| {
                write_reference(w, "w:commentReference", &[("w:id", id)])
            });
            if let Some(style) = run
                .child_mut("w:rPr")
                .and_then(|props| props.child_mut("w:rStyle"))
            {
                style.set_attr("w:val", styles.style(&COMMENT_REFERENCE));
            }
            if let Some(mark) = run.child_mut("w:commentReference") {
                mark.set_attr(NEW, "1");
            }
            after.push(run);
        }
    }
}

/// Takes the marks of some comments out of a part, but for new ones.
pub(super) fn clean(root: &mut Elem, gone: &HashSet<String>) {
    let is_old = |elem: &Elem| {
        elem.attr(NEW).is_none() && elem.attr("w:id").is_some_and(|id| gone.contains(id.trim()))
    };
    root.edit(&mut |elem| {
        let is_gone = match elem.name() {
            "w:commentRangeStart" | "w:commentRangeEnd" => is_old(elem),
            // A run that held nothing but the mark goes with it.
            "w:r" => {
                let mut inside = elem.elements().filter(|elem| !elem.is("w:rPr")).peekable();
                inside.peek().is_some()
                    && inside.all(|elem| elem.is("w:commentReference") && is_old(elem))
            }
            "w:commentReference" => is_old(elem),
            _ => false,
        };
        if is_gone {
            return Edit::Drop;
        }
        if elem.attr(NEW).is_none() {
            return Edit::Keep;
        }
        let mut elem = elem.clone();
        elem.remove_attr(NEW);
        Edit::Change(elem)
    });
}

/// The names of the moves of text in the file, by their numbers in the
/// document. Both ends of one have its name.
#[derive(Default)]
pub(super) struct MoveNames(pub HashMap<u64, String>);

impl MoveNames {
    fn name(&mut self, id: u64) -> String {
        if let Some(name) = self.0.get(&id) {
            return name.clone();
        }
        let is_free = |name: &String| !self.0.values().any(|known| known == name);
        let name = (id..).map(|number| format!("move{number}")).find(is_free);
        let name = name.unwrap_or_default();
        self.0.insert(id, name.clone());
        name
    }
}

/// Where text was moved from, or to.
fn is_from(name: &str) -> bool {
    name.starts_with("w:moveFrom")
}

/// What there is of moves in a part, in the order the text has it: the mark
/// that ends a paragraph comes after what is in that.
enum Moving {
    Start(RangeId),
    End(RangeId),
    /// Something that was moved.
    Text(Moved),
}

/// A range of moved text: whether it was moved from there, and its number.
type RangeId = (bool, String);

struct Moved {
    is_from: bool,
    /// Its number and who moved it, if that is new.
    new: Option<(u64, Elem)>,
    /// Where it stands: the place of each element in the one around it.
    path: Vec<usize>,
    /// Whether it is the mark that ends the paragraph that stands there.
    is_mark: bool,
}

/// Collects what there is of moves.
fn moving(elem: &Elem, path: &mut Vec<usize>, found: &mut Vec<Moving>) {
    let text = |elem: &Elem, path: &[usize], is_mark: bool| {
        let number = elem.attr(MOVE).and_then(|id| id.parse().ok());
        Moving::Text(Moved {
            is_from: is_from(elem.name()),
            new: number.map(|number| (number, elem.clone())),
            path: path.to_vec(),
            is_mark,
        })
    };
    let mark = elem.at(&["w:pPr", "w:rPr"]).filter(|_| elem.is("w:p"));
    let marks = mark.into_iter().flat_map(Elem::elements);
    let marks = marks.filter(|mark| matches!(mark.name(), "w:moveFrom" | "w:moveTo"));
    let marks: Vec<&Elem> = marks.collect();
    if matches!(elem.name(), "w:moveFrom" | "w:moveTo") {
        found.push(text(elem, path, false));
    }
    let id = || elem.attr("w:id").unwrap_or_default().trim().to_owned();
    match elem.name() {
        "w:moveFromRangeStart" | "w:moveToRangeStart" => {
            found.push(Moving::Start((is_from(elem.name()), id())));
        }
        "w:moveFromRangeEnd" | "w:moveToRangeEnd" => {
            found.push(Moving::End((is_from(elem.name()), id())));
        }
        "w:pPr" | "w:rPr" => return,
        _ => {}
    }
    for (index, item) in elem.items().iter().enumerate() {
        if let Some(inner) = item.as_elem() {
            path.push(index);
            moving(inner, path, found);
            path.pop();
        }
    }
    for mark in marks {
        found.push(text(mark, path, true));
    }
}

/// The ranges that begin and end in a part and have moved text in them.
fn ranges_in(root: &Elem) -> HashSet<RangeId> {
    let mut found = Vec::new();
    moving(root, &mut Vec::new(), &mut found);
    let mut open: HashMap<RangeId, bool> = HashMap::new();
    let mut whole = HashSet::new();
    for item in found {
        match item {
            Moving::Start(id) => drop(open.insert(id, false)),
            Moving::Text(text) => {
                let same = open
                    .iter_mut()
                    .filter(|((from, _), _)| *from == text.is_from);
                same.for_each(|(_, has_text)| *has_text = true);
            }
            Moving::End(id) => {
                if open.remove(&id) == Some(true) {
                    whole.insert(id);
                }
            }
        }
    }
    whole
}

/// Sees to the marks around moved text: those go that have none between them
/// any more, and what is newly in a move is marked. `last` is the last
/// number given out.
fn mark_moves(root: &mut Elem, was: &Elem, names: &mut MoveNames, last: &mut i64) {
    let (old, new) = (ranges_in(was), ranges_in(root));
    let gone: HashSet<&RangeId> = old.difference(&new).collect();
    if !gone.is_empty() {
        root.edit(&mut |elem| {
            let name = elem.name();
            let is_mark = name.starts_with("w:move") && name.contains("Range");
            let id = || elem.attr("w:id").unwrap_or_default().trim().to_owned();
            match is_mark && gone.contains(&(is_from(name), id())) {
                true => Edit::Drop,
                false => Edit::Keep,
            }
        });
    }
    let mut found = Vec::new();
    moving(root, &mut Vec::new(), &mut found);
    // The first and the last text of each move that is in no range.
    let mut bare: BTreeMap<(bool, u64), (Moved, Vec<usize>)> = BTreeMap::new();
    let mut open: Vec<bool> = Vec::new();
    for item in found {
        match item {
            Moving::Start((from, _)) => open.push(from),
            Moving::End((from, _)) => {
                if let Some(place) = open.iter().position(|open| *open == from) {
                    open.remove(place);
                }
            }
            Moving::Text(text) => {
                let Some((id, _)) = text.new.as_ref().filter(|_| !open.contains(&text.is_from))
                else {
                    continue;
                };
                let end = text.path.clone();
                let known = bare.entry((text.is_from, *id));
                known.or_insert_with(|| (text, Vec::new())).1 = end;
            }
        }
    }
    // What goes in where, from the back, so that the places before hold.
    let mut marks: Vec<(Vec<usize>, Elem)> = Vec::new();
    for ((from, id), (first, last_path)) in bare {
        let Some((_, says)) = &first.new else {
            continue;
        };
        *last += 1;
        let side = if from { "From" } else { "To" };
        let scope = root.scope().clone();
        let mark = |end: &str| {
            let name = format!("w:move{side}Range{end}");
            Elem::new(&scope, &name).with("w:id", last.to_string())
        };
        let mut start = mark("Start");
        for name in ["w:author", "w:date", "w16du:dateUtc"] {
            start.put_attr(name, says.attr(name));
        }
        start.set_attr("w:name", names.name(id));
        let mut place = first.path.clone();
        if first.is_mark {
            // Behind all that is in the paragraph.
            place.push(usize::MAX);
        }
        marks.push((place, start));
        let mut place = last_path;
        if let Some(step) = place.last_mut() {
            *step += 1;
        }
        marks.push((place, mark("End")));
    }
    marks.sort_by(|(a, _), (b, _)| b.cmp(a));
    for (path, mark) in marks {
        put(root, &path, mark);
    }
}

/// Puts an element where a path of places leads.
fn put(elem: &mut Elem, path: &[usize], new: Elem) {
    match path {
        [] => {}
        [place] => {
            let place = (*place).min(elem.items().len());
            elem.items_mut().insert(place, new.into());
        }
        [place, rest @ ..] => {
            let inner = elem.items_mut().get_mut(*place);
            if let Some(inner) = inner.and_then(Item::as_elem_mut) {
                put(inner, rest, new);
            }
        }
    }
}

/// Finishes what a part says of tracked changes: the marks around what was
/// moved, and the numbers of changes, those that are new and those that were
/// cut in two or copied, where the file had them once.
pub(super) fn finish_changes(root: &mut Elem, was: &Elem, names: &mut MoveNames) {
    fn id_of(elem: &Elem) -> Option<String> {
        is_change(elem.name()).then(|| elem.attr("w:id").map(|id| id.trim().to_owned()))?
    }
    let counts = |root: &Elem| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        root.walk(&mut |elem| {
            if let Some(id) = id_of(elem) {
                *counts.entry(id).or_default() += 1;
            }
        });
        counts
    };
    let mut old = counts(was);
    old.insert(NO_NUMBER.to_owned(), 0);
    let mut last: i64 = 0;
    let (mut has_moves, mut has_dates) = (false, false);
    for (root, is_new) in [(&*root, true), (was, false)] {
        root.walk(&mut |elem| {
            let id = elem.attr("w:id").and_then(|id| id.trim().parse().ok());
            // Word has no more than these.
            last = last.max(id.filter(|id| *id < 0x7fff_0000).unwrap_or(0));
            has_moves |= elem.name().starts_with("w:move");
            has_dates |= is_new && elem.attr("w16du:dateUtc").is_some();
        });
    }
    if has_moves {
        mark_moves(root, was, names, &mut last);
    }
    let new = counts(root);
    if new
        .iter()
        .all(|(id, count)| *count <= old.get(id).copied().unwrap_or(1))
    {
        return;
    }
    if has_dates {
        root.let_ignore("w16du");
    }
    let scope = root.scope().clone();
    root.edit(&mut |elem| {
        let Some(id) = id_of(elem) else {
            return Edit::Keep;
        };
        let left = old.entry(id).or_insert(1);
        match left.checked_sub(1) {
            Some(less) => {
                *left = less;
                Edit::Keep
            }
            None => {
                last += 1;
                let mut elem = elem.clone().with("w:id", last.to_string());
                elem.remove_attr(MOVE);
                elem.declare_less("w16du", &scope);
                Edit::Change(elem)
            }
        }
    });
}
