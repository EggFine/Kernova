//! What comes in pairs around text: the marks of bookmarks, comments and
//! fields.

use super::atoms::{Part, Source};
use super::weave::At;
use kernova_ooxml::tree::{Elem, Item};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What a mark is to the text around it, which says where it goes when that
/// goes: a start to what follows it, an end to what stands before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Start,
    End,
    /// Before a letter of the text now.
    Before(At),
    /// After one.
    After(At),
}

/// The kinds of ranges marked by a start and an end with one `w:id`.
const RANGES: &[(&str, &str)] = &[
    ("w:bookmarkStart", "w:bookmarkEnd"),
    ("w:commentRangeStart", "w:commentRangeEnd"),
    ("w:permStart", "w:permEnd"),
    ("w:moveFromRangeStart", "w:moveFromRangeEnd"),
    ("w:moveToRangeStart", "w:moveToRangeEnd"),
    ("w:customXmlInsRangeStart", "w:customXmlInsRangeEnd"),
    ("w:customXmlDelRangeStart", "w:customXmlDelRangeEnd"),
    (
        "w:customXmlMoveFromRangeStart",
        "w:customXmlMoveFromRangeEnd",
    ),
    ("w:customXmlMoveToRangeStart", "w:customXmlMoveToRangeEnd"),
];

/// An atom: its paragraph and its number in it.
pub(super) type AtomAt = (usize, usize);

/// The marks of a text.
#[derive(Default)]
pub(super) struct Marks {
    /// Those that go, because all they were around is gone.
    pub gone: HashSet<AtomAt>,
    /// The others, in order.
    pub edges: Vec<(AtomAt, Edge)>,
    /// The letters that were a link by a field that goes.
    pub unlinked: HashSet<At>,
    /// The fields that stay: their marks, and the letters in each.
    pub fields: Vec<(Vec<AtomAt>, Vec<At>)>,
}

/// What has to be known of the letters.
pub(super) trait Letters {
    /// Where a letter is now, if it is still there.
    fn now_at(&self, at: At) -> Option<At>;
    fn is_kept(&self, at: At) -> bool {
        self.now_at(at).is_some()
    }
    /// Whether the link of a letter that is still there is another now.
    fn is_relinked(&self, at: At) -> bool;
    /// Whether all between two letters of the text now is one link.
    fn is_one_link(&self, from: At, to: At) -> bool;
    /// How many letters a paragraph had, without its end.
    fn count(&self, paragraph: usize) -> usize;
}

/// A mark in a text: its atom, and the letter it stands before.
#[derive(Clone, Copy, Debug)]
struct Mark {
    atom: AtomAt,
    at: At,
}

/// A field: its marks up to the start of its result, and the others.
#[derive(Default)]
struct FieldMarks {
    start: Vec<Mark>,
    /// Whether its result has started.
    has_result: bool,
    instruction: String,
}

/// Whether a paragraph has any marks in it.
pub(super) fn any(elem: &Elem) -> bool {
    elem.elements().any(|child| {
        is_mark(child) || (!matches!(child.name(), "w:pPr" | "w:rPr" | "w:drawing") && any(child))
    })
}

fn is_mark(elem: &Elem) -> bool {
    let name = elem.name();
    matches!(
        name,
        "w:fldChar" | "w:instrText" | "w:delInstrText" | "w:commentReference"
    ) || RANGES
        .iter()
        .any(|(start, end)| *start == name || *end == name)
}

/// The mark an element of a paragraph is, or the only thing a run in it
/// holds.
fn mark_in(item: &Item) -> Option<&Elem> {
    let elem = item.as_elem()?;
    if is_mark(elem) {
        return Some(elem);
    }
    if !elem.is("w:r") {
        return None;
    }
    let mut inside = elem.elements().filter(|elem| !elem.is("w:rPr"));
    let mark = inside.next().filter(|elem| is_mark(elem))?;
    inside.next().is_none().then_some(mark)
}

/// Whether an element is of a field, but for its end.
pub(super) fn is_field_mark(item: &Item) -> bool {
    let names = ["w:fldChar", "w:instrText", "w:delInstrText"];
    mark_in(item).is_some_and(|mark| names.contains(&mark.name())) && !ends_field(item)
}

/// Whether an element is the end of a field.
pub(super) fn ends_field(item: &Item) -> bool {
    mark_in(item)
        .is_some_and(|mark| mark.is("w:fldChar") && mark.attr("w:fldCharType") == Some("end"))
}

impl Marks {
    /// Looks through the paragraphs that have marks, in order.
    pub fn find(sources: &[(usize, Rc<Source<'_>>)], letters: &dyn Letters) -> Marks {
        let mut marks = Marks::default();
        let mut fields: Vec<FieldMarks> = Vec::new();
        let mut open: HashMap<(&str, String), Mark> = HashMap::new();
        let mut comments: HashMap<String, (Mark, Mark)> = HashMap::new();
        let mut references: Vec<(String, Mark)> = Vec::new();
        for (paragraph, source) in sources {
            for (index, atom) in source.atoms.iter().enumerate() {
                if atom.part != Part::Unknown {
                    continue;
                }
                let mark = Mark {
                    atom: (*paragraph, index),
                    at: (*paragraph, atom.at),
                };
                let Some(elem) = mark_in(atom.item) else {
                    // Whatever else a field's instruction holds goes with it.
                    if let Some(field) = fields.last_mut().filter(|field| !field.has_result) {
                        field.start.push(mark);
                    }
                    continue;
                };
                let id = elem.attr("w:id").unwrap_or_default().trim().to_owned();
                match (elem.name(), elem.attr("w:fldCharType").map(str::trim)) {
                    ("w:fldChar", Some("begin")) => fields.push(FieldMarks {
                        start: vec![mark],
                        ..FieldMarks::default()
                    }),
                    ("w:fldChar", Some("separate")) => {
                        if let Some(field) = fields.last_mut() {
                            field.start.push(mark);
                            field.has_result = true;
                        }
                    }
                    ("w:fldChar", Some("end")) => {
                        if let Some(field) = fields.pop() {
                            marks.field(field, mark, letters);
                        }
                    }
                    ("w:instrText" | "w:delInstrText", _) => {
                        if let Some(field) = fields.last_mut().filter(|field| !field.has_result) {
                            field.start.push(mark);
                            field.instruction.push_str(&elem.text());
                        }
                    }
                    ("w:commentReference", _) => references.push((id, mark)),
                    (name, _) => {
                        if let Some((start, _)) = RANGES.iter().find(|(start, _)| *start == name) {
                            open.insert((start, id), mark);
                        } else if let Some((start, _)) = RANGES.iter().find(|(_, end)| *end == name)
                            && let Some(first) = open.remove(&(*start, id.clone()))
                        {
                            if *start == "w:commentRangeStart" {
                                comments.insert(id, (first, mark));
                            } else {
                                marks.pair(&[first], &[mark], letters);
                            }
                        }
                    }
                }
            }
        }
        // A comment's own mark goes with its range.
        for (id, mark) in references {
            match comments.remove(&id) {
                Some((start, end)) => marks.pair(&[start], &[end, mark], letters),
                None => marks.pair(&[mark], &[], letters),
            }
        }
        for (start, end) in comments.into_values() {
            marks.pair(&[start], &[end], letters);
        }
        // One that has no other end, or has it between paragraphs, stays.
        for mark in open.into_values() {
            marks.edges.push((mark.atom, Edge::Start));
        }
        for mark in fields.into_iter().flat_map(|field| field.start) {
            marks.edges.push((mark.atom, Edge::Start));
        }
        marks.edges.sort_by_key(|(atom, _)| *atom);
        marks
    }

    fn field(&mut self, field: FieldMarks, end: Mark, letters: &dyn Letters) {
        let from = field.start.last().unwrap_or(&end).at;
        let is_link = (field.instruction.trim_start().get(..9))
            .is_some_and(|word| word.eq_ignore_ascii_case("HYPERLINK"));
        let is_torn = || {
            let kept: Vec<At> = between(from, end.at, letters)
                .filter_map(|at| letters.now_at(at))
                .collect();
            let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
                return false;
            };
            !kept.is_sorted() || !letters.is_one_link(*first, *last)
        };
        let is_other = || between(from, end.at, letters).any(|at| letters.is_relinked(at));
        if is_link && (is_other() || is_torn()) {
            self.unlinked.extend(between(from, end.at, letters));
            self.gone.extend(field.start.iter().map(|mark| mark.atom));
            self.gone.insert(end.atom);
            return;
        }
        let atoms = field.start.iter().chain([&end]).map(|mark| mark.atom);
        self.fields
            .push((atoms.collect(), between(from, end.at, letters).collect()));
        self.pair(&field.start, &[end], letters);
    }

    /// Decides on marks that belong together.
    fn pair(&mut self, starts: &[Mark], ends: &[Mark], letters: &dyn Letters) {
        let all = || starts.iter().chain(ends);
        let (Some(first), Some(last)) = (starts.last(), all().next_back()) else {
            return;
        };
        let last = ends.first().unwrap_or(last);
        let mut inside = between(first.at, last.at, letters).peekable();
        let is_point = inside.peek().is_none();
        let goes = match is_point {
            // It marks a place: that is gone when there is nothing left on
            // either side of it.
            true => {
                let (b, at) = first.at;
                let after = letters.is_kept((b, at));
                let before = match at {
                    0 => (0..=letters.count(b)).any(|letter| letters.is_kept((b, letter))),
                    _ => letters.is_kept((b, at - 1)),
                };
                !after && !before
            }
            false => !inside.any(|at| letters.is_kept(at)),
        };
        if goes {
            self.gone.extend(all().map(|mark| mark.atom));
            return;
        }
        let edge = |mark: &Mark, edge| (mark.atom, edge);
        // Of text that was torn apart they are around what is in order.
        let kept: Vec<At> = between(first.at, last.at, letters)
            .filter_map(|at| letters.now_at(at))
            .collect();
        if !is_point && !kept.is_sorted() {
            let pairs: Vec<(usize, usize)> = {
                let mut order: Vec<At> = kept.clone();
                order.sort_unstable();
                let place = |at: &At| order.binary_search(at).unwrap_or_default();
                kept.iter().map(place).enumerate().collect()
            };
            let rising = super::weave::rising(&pairs);
            if let (Some((from, _)), Some((to, _))) = (rising.first(), rising.last()) {
                let (from, to) = (Edge::Before(kept[*from]), Edge::After(kept[*to]));
                self.edges
                    .extend(starts.iter().map(|mark| edge(mark, from)));
                self.edges.extend(ends.iter().map(|mark| edge(mark, to)));
                return;
            }
        }
        match is_point {
            // They stay together, in their order.
            true => self.edges.extend(all().map(|mark| edge(mark, Edge::End))),
            false => {
                self.edges
                    .extend(starts.iter().map(|mark| edge(mark, Edge::Start)));
                self.edges
                    .extend(ends.iter().map(|mark| edge(mark, Edge::End)));
            }
        }
    }
}

/// The letters from one place to before another. The ends of paragraphs
/// count only where there is nothing else.
pub(super) fn between(from: At, to: At, letters: &dyn Letters) -> impl Iterator<Item = At> {
    let mut found = Vec::new();
    let mut ends = Vec::new();
    for b in from.0..=to.0 {
        let count = letters.count(b);
        let start = if b == from.0 { from.1 } else { 0 };
        let end = if b == to.0 { to.1 } else { count };
        found.extend((start..end.min(count)).map(|letter| (b, letter)));
        if b < to.0 {
            ends.push((b, count));
        }
    }
    if found.is_empty() { ends } else { found }.into_iter()
}
