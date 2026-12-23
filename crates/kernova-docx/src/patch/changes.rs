//! Tracked changes in a part that is finished but for this: each has a number
//! of its own, and marks say from where to where text belongs to a move.
//!
//! A move that is said right by the marks the file has keeps them. The marks
//! of others, such as one that text was put into or that was rejected in
//! part, are made anew around all that belongs to it.

use super::props::{MOVE, NO_NUMBER};
use crate::vocab::is_change;
use kernova_ooxml::tree::{Edit, Elem, Item};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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

/// Whether text was moved from there, or to there.
fn is_from(name: &str) -> bool {
    name.starts_with("w:moveFrom")
}

/// One end of a move: whether text was moved from there, and its name.
type End = (bool, String);

/// What there is of moves in a part, in the order the text has it. The mark
/// that ends a paragraph comes after what is in that.
enum Moving {
    Paragraph,
    /// A range begins, with its number.
    Start(End, String),
    /// A range ends: whether text was moved from there, and its number.
    Stop(bool, String),
    Text(Moved),
}

/// Something that was moved.
struct Moved {
    is_from: bool,
    /// The number of the change, and that of the move if this is new.
    id: String,
    new: Option<u64>,
    /// Who moved it, and when.
    says: Vec<(&'static str, String)>,
    /// Where it stands: the place of each element in the one around it.
    path: Vec<usize>,
    /// Whether it is the mark that ends the paragraph that stands there.
    is_mark: bool,
}

const BY: [&str; 3] = ["w:author", "w:date", "w16du:dateUtc"];

fn id_of(elem: &Elem) -> String {
    elem.attr("w:id").unwrap_or_default().trim().to_owned()
}

/// Collects what there is of moves.
fn moving(elem: &Elem, path: &mut Vec<usize>, found: &mut Vec<Moving>) {
    let text = |elem: &Elem, path: &[usize], is_mark: bool| {
        let says = BY.map(|name| elem.attr(name).map(|says| (name, says.to_owned())));
        Moving::Text(Moved {
            is_from: is_from(elem.name()),
            id: id_of(elem),
            new: elem.attr(MOVE).and_then(|id| id.parse().ok()),
            says: says.into_iter().flatten().collect(),
            path: path.to_vec(),
            is_mark,
        })
    };
    let is_text = |elem: &&Elem| matches!(elem.name(), "w:moveFrom" | "w:moveTo");
    let name = elem.name();
    match name {
        "w:p" => found.push(Moving::Paragraph),
        "w:pPr" | "w:rPr" => return,
        "w:moveFromRangeStart" | "w:moveToRangeStart" => {
            let own = elem.attr("w:name").unwrap_or_default().trim();
            found.push(Moving::Start((is_from(name), own.to_owned()), id_of(elem)));
        }
        "w:moveFromRangeEnd" | "w:moveToRangeEnd" => {
            found.push(Moving::Stop(is_from(name), id_of(elem)));
        }
        _ if is_text(&elem) => found.push(text(elem, path, false)),
        _ => {}
    }
    for (index, item) in elem.items().iter().enumerate() {
        if let Some(inner) = item.as_elem() {
            path.push(index);
            moving(inner, path, found);
            path.pop();
        }
    }
    let mark = elem.at(&["w:pPr", "w:rPr"]).filter(|_| name == "w:p");
    let marks = mark.into_iter().flat_map(Elem::elements).filter(is_text);
    found.extend(marks.map(|mark| text(mark, path, true)));
}

/// All that was moved in a part, each with the name of the move that the
/// marks say it belongs to. It is read as the import does.
fn moved(root: &Elem) -> Vec<(Moved, Option<String>)> {
    let mut found = Vec::new();
    moving(root, &mut Vec::new(), &mut found);
    let mut open: Vec<(End, String)> = Vec::new();
    let mut ended: Vec<End> = Vec::new();
    let mut all = Vec::new();
    for item in found {
        match item {
            Moving::Paragraph => ended.clear(),
            Moving::Start(end, id) if !end.1.is_empty() => open.push((end, id)),
            Moving::Start(..) => {}
            Moving::Stop(side, id) => {
                let is_it = |(end, own): &mut (End, String)| end.0 == side && *own == id;
                ended.extend(open.extract_if(.., is_it).map(|(end, _)| end));
            }
            Moving::Text(text) => {
                let mut open = open.iter().map(|(end, _)| end);
                let last = open.rfind(|end| end.0 == text.is_from);
                let before = || {
                    let mut ended = ended.iter().filter(|_| text.is_mark);
                    ended.rfind(|end| end.0 == text.is_from)
                };
                let name = last.or_else(before).map(|end| end.1.clone());
                all.push((text, name));
            }
        }
    }
    all
}

/// The names of the moves that what is in a part belongs to.
struct Known {
    /// By the numbers of the changes, if those are of one move only.
    own: HashMap<String, Option<Option<String>>>,
}

impl Known {
    fn new(was: &[(Moved, Option<String>)]) -> Known {
        let mut own: HashMap<String, Option<Option<String>>> = HashMap::new();
        for (text, name) in was {
            let known = own.entry(text.id.clone());
            let known = known.or_insert_with(|| Some(name.clone()));
            if known.as_ref() != Some(name) {
                *known = None;
            }
        }
        Known { own }
    }

    /// The move that something belongs to, where the marks say `said`.
    fn of(&self, text: &Moved, said: &Option<String>, names: &mut MoveNames) -> Option<String> {
        match text.new {
            Some(id) => Some(names.name(id)),
            None => match self.own.get(&text.id) {
                Some(Some(name)) => name.clone(),
                _ => said.clone(),
            },
        }
    }
}

/// Sees to the marks around what was moved: those go that have nothing
/// between them any more, and those that are wrong are made anew. `last` is
/// the last number given out.
fn mark_moves(root: &mut Elem, was: &Elem, names: &mut MoveNames, last: &mut i64) {
    let was = moved(was);
    let known = Known::new(&was);
    let mut wrong: BTreeSet<End> = BTreeSet::new();
    let mut there: HashSet<End> = HashSet::new();
    for (text, said) in moved(root) {
        let name = known.of(&text, &said, names);
        if name != said {
            let both = [&name, &said].into_iter().flatten();
            wrong.extend(both.map(|name| (text.is_from, name.clone())));
        }
        there.extend(name.map(|name| (text.is_from, name)));
    }
    let had = was.into_iter();
    let had = had.filter_map(|(text, name)| Some((text.is_from, name?)));
    let gone: HashSet<End> = had.filter(|end| !there.contains(end)).collect();
    if wrong.is_empty() && gone.is_empty() {
        return;
    }

    let mut ranges: HashSet<(bool, String)> = HashSet::new();
    root.walk(&mut |elem| {
        if matches!(elem.name(), "w:moveFromRangeStart" | "w:moveToRangeStart") {
            let name = elem.attr("w:name").unwrap_or_default().trim();
            let end = (is_from(elem.name()), name.to_owned());
            if wrong.contains(&end) || gone.contains(&end) {
                ranges.insert((end.0, id_of(elem)));
            }
        }
    });
    root.edit(&mut |elem| {
        let name = elem.name();
        let is_mark = name.starts_with("w:move") && name.contains("Range");
        match is_mark && ranges.contains(&(is_from(name), id_of(elem))) {
            true => Edit::Drop,
            false => Edit::Keep,
        }
    });

    // The first and the last text of each.
    let mut ends: BTreeMap<End, (Moved, Vec<usize>)> = BTreeMap::new();
    for (text, said) in moved(root) {
        let name = known.of(&text, &said, names);
        let end = name.map(|name| (text.is_from, name));
        if let Some(end) = end.filter(|end| wrong.contains(end)) {
            let path = text.path.clone();
            ends.entry(end).or_insert_with(|| (text, Vec::new())).1 = path;
        }
    }
    let mut marks: Vec<(Vec<usize>, Elem)> = Vec::new();
    let mut says = ends.values().flat_map(|(first, _)| &first.says);
    if says.any(|(name, _)| *name == "w16du:dateUtc") {
        root.let_ignore("w16du");
    }
    let scope = root.scope().clone();
    for ((is_from, name), (first, mut last_path)) in ends {
        *last += 1;
        let side = if is_from { "From" } else { "To" };
        let mark = |end: &str| {
            let name = format!("w:move{side}Range{end}");
            Elem::new(&scope, &name).with("w:id", last.to_string())
        };
        let mut start = mark("Start");
        for (name, says) in &first.says {
            start.set_attr(name, says);
        }
        start.set_attr("w:name", name);
        let mut place = first.path;
        if first.is_mark {
            // Behind all that is in the paragraph.
            place.push(usize::MAX);
        }
        marks.push((place, start));
        if let Some(step) = last_path.last_mut() {
            *step += 1;
        }
        marks.push((last_path, mark("End")));
    }
    // From the back, so that the places before hold.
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
    fn number_of(elem: &Elem) -> Option<String> {
        is_change(elem.name()).then(|| elem.attr("w:id").map(|id| id.trim().to_owned()))?
    }
    let counts = |root: &Elem| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        root.walk(&mut |elem| {
            if let Some(id) = number_of(elem) {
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
        let Some(id) = number_of(elem) else {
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
