//! The text of a part, paragraph by paragraph, as it is now, made from what
//! the part has.
//!
//! The letters each paragraph has now are matched with those of the file. A
//! letter that stayed keeps the element it is in, with all the file says of
//! it and around it; a new one joins the letter before it. What shows
//! nothing in Kernova keeps its place between the letters, such as the
//! marks of bookmarks, comments and fields. It goes when all there was
//! around it goes. Marks that come in pairs go together or stay together.
//!
//! What a tracked change put in or took out is in an element that says so.
//! That stays around the letters of which it still holds, and goes from
//! around those where it was accepted or rejected; see [`tracked`].

use super::atoms::{Atom, Letter, Part, Source, letters};
use super::base::{Base, BaseText};
use super::marks::{self, Edge, Letters, Marks};
use super::out::Out;
use super::props::{FileIds, Format, SIDES, Said, edit_elem, look, respace, restyle};
use super::ranges::{NewMarks, Thread, on};
use crate::DocxError;
use crate::import::trace::Span;
use kernova_document::{
    BlockId, ImageId, InlineImage, Paragraph, ParagraphProps, RunProps, StoryId, StyleId,
    TrackedEdit,
};
use kernova_ooxml::diff::{common, meant};
use kernova_ooxml::tree::{Elem, Item, Scope};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

mod tracked;

use tracked::{Decided, Edits, Side, edits, scope_of_changes, side_of};

/// A paragraph of the file, or of the text as it is now, by its number.
type Place = usize;

/// A letter: its paragraph and its number in it. The end of a paragraph
/// counts as its last letter.
pub(super) type At = (Place, usize);

/// A paragraph as it goes into the file.
pub(super) struct Woven {
    pub elem: Elem,
    /// The paragraph of the file that it is now.
    pub was: Option<Place>,
    /// The one that it goes on from or is a copy of.
    pub like: Option<Place>,
    /// Whether it is just as it was.
    pub is_same: bool,
}

/// Something in a paragraph, with what goes around it.
struct Leaf {
    chain: Vec<Wrap>,
    item: Item,
    /// The atom it is, if it is just as it was.
    atom: Option<(Place, usize)>,
}

impl Leaf {
    /// The same in other elements.
    fn within(mut self, chain: Vec<Wrap>) -> Leaf {
        if self.chain != chain {
            self.chain = chain;
            self.atom = None;
        }
        self
    }
}

/// What a letter has of a `w:sym`, which holds its own font.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Symbol {
    None,
    /// It is the same, in this atom.
    Same((Place, usize)),
    /// It takes after one, but is text of its own.
    Other,
}

/// An element around others.
#[derive(Clone, Debug, PartialEq)]
enum Wrap {
    /// One of the file, by its paragraph and where it starts.
    Own(Place, usize),
    /// A run that looks otherwise than the one of the file it comes from:
    /// from the first look to the second.
    Run(Option<(Place, usize)>, usize, usize),
    /// A new link.
    Link(String),
    /// A change that is being tracked, where the file says of none, or of
    /// another.
    Edit(Side, Rc<TrackedEdit>),
}

/// Where something that is no letter goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Spot {
    /// The start of a paragraph.
    Start(Place),
    Before(At),
    After(At),
}

pub(super) struct Weaver<'w, 't> {
    base: &'w Base<'t>,
    text: &'w BaseText<'t>,
    now: Vec<(BlockId, &'w Paragraph)>,
    ids: &'w FileIds,
    sources: Vec<Option<Rc<Source<'w>>>>,
    /// The paragraph of the file that each one now is, letter for letter.
    whole: Vec<Option<Place>>,
    /// The same from the file's side.
    whole_of: Vec<Option<Place>>,
    /// The letters of paragraphs that changed, with their formatting.
    letters: HashMap<Place, Vec<(Letter, &'w RunProps)>>,
    /// Where each letter now was in the file.
    found: HashMap<Place, Vec<Option<At>>>,
    /// Where a new letter looks to have been copied from.
    like: HashMap<At, At>,
    /// Where each letter of a paragraph that changed is now.
    kept: HashMap<Place, Vec<Option<At>>>,
    /// The paragraph of the file that each one that changed goes on from,
    /// and whether another one is that already.
    from: HashMap<Place, (Place, bool)>,
    /// The first that goes on from each paragraph of the file.
    first: HashMap<Place, Place>,
    spots: HashMap<Spot, Vec<(Place, usize)>>,
    looks: Vec<RunProps>,
    /// The letters that were a link by a field that goes.
    unlinked: HashSet<At>,
    /// The tracked changes that are on the marks of fields now, where those
    /// of what is in the field are others than they were.
    on_marks: HashMap<(Place, usize), Decided>,
    /// The elements of tracked changes that go from around everything, for
    /// what is in them in turn is not all in one of them any more.
    loose: HashSet<(Place, usize)>,
    /// The prefixes for what says of a tracked change.
    scope: Arc<Scope>,
    /// The marks of comments to put in, and the comments whose old ones go.
    pub marks: NewMarks,
    /// Whether something the file had was changed into plain text.
    pub flattened: bool,
}

/// How much text has to be the same for new text to count as copied.
const MIN_COPIED: usize = 4;

impl<'w, 't> Weaver<'w, 't> {
    pub fn new(
        base: &'w Base<'t>,
        text: &'w BaseText<'t>,
        now: Vec<(BlockId, &'w Paragraph)>,
        ids: &'w FileIds,
    ) -> Self {
        let mut weaver = Weaver {
            base,
            text,
            whole: vec![None; now.len()],
            whole_of: vec![None; text.paragraphs.len()],
            sources: vec![None; text.paragraphs.len()],
            now,
            ids,
            letters: HashMap::new(),
            found: HashMap::new(),
            like: HashMap::new(),
            kept: HashMap::new(),
            from: HashMap::new(),
            first: HashMap::new(),
            spots: HashMap::new(),
            looks: vec![RunProps::default()],
            unlinked: HashSet::new(),
            on_marks: HashMap::new(),
            loose: HashSet::new(),
            scope: scope_of_changes(text.root),
            marks: NewMarks::default(),
            flattened: false,
        };
        weaver.match_paragraphs();
        weaver
    }

    /// Finds which comments are on other text than they were, and marks what
    /// they are on now.
    pub fn mark_comments(&mut self, threads: &HashMap<StoryId, Thread>) {
        let olds = &self.text.paragraphs;
        let was = on(self.text.order.iter().map(|b| (*b, &olds[*b].paragraph)));
        let now = on(self.now.iter().enumerate().map(|(n, (_, now))| (n, *now)));
        let mut threads: Vec<(&StoryId, &Thread)> = threads.iter().collect();
        threads.sort_by_key(|(id, _)| (now.get(id).map(|(first, _)| *first), **id));
        for (id, thread) in threads {
            let is_there = |(first, last): (At, At)| {
                let places = was.get(id).map(|(a, b)| (self.now_at(*a), self.now_at(*b)));
                let next = (last.0, last.1 + 1);
                let is_followed = match (self.found.get(&next.0), self.letters.get(&next.0)) {
                    (Some(found), Some(letters)) if next.1 < letters.len() => {
                        found[next.1].is_none()
                    }
                    _ => false,
                };
                // Where text was moved out of it, the marks could go along.
                let is_whole = || {
                    let all = was.get(id).map(|(a, b)| marks::between(*a, *b, self));
                    let places = all.into_iter().flatten().filter_map(|at| self.now_at(at));
                    places.is_sorted()
                };
                places == Some((Some(first), Some(last))) && !is_followed && is_whole()
            };
            let scope = self.text.scope();
            match now.get(id).copied() {
                None => self.marks.gone.extend(thread.was.iter().cloned()),
                Some(on) if is_there(on) => {
                    let is_new = |id: &&String| !thread.was.contains(id);
                    let new: Vec<String> = thread.now.iter().filter(is_new).cloned().collect();
                    if !new.is_empty() {
                        self.marks.add(scope, &new, on, self.ids);
                    }
                    let is_gone = |id: &&String| !thread.now.contains(id);
                    let gone = thread.was.iter().filter(is_gone).cloned();
                    self.marks.gone.extend(gone);
                }
                Some(on) => {
                    self.marks.gone.extend(thread.was.iter().cloned());
                    self.marks.add(scope, &thread.now, on, self.ids);
                }
            }
        }
    }

    /// Whether every paragraph is there still, in its order, and none is
    /// new.
    pub fn is_same(&self) -> bool {
        self.whole.len() == self.text.order.len()
            && (self.whole.iter().zip(&self.text.order)).all(|(whole, b)| *whole == Some(*b))
    }

    fn source(&mut self, place: Place) -> Rc<Source<'w>> {
        let text = self.text;
        self.sources[place]
            .get_or_insert_with(|| {
                let paragraph = &text.paragraphs[place];
                Rc::new(Source::new(paragraph.elem, &paragraph.pieces))
            })
            .clone()
    }

    /// Finds the paragraphs that are as they were, and matches the letters
    /// of the others.
    fn match_paragraphs(&mut self) {
        let olds = &self.text.paragraphs;
        let by_id: HashMap<BlockId, Place> = (olds.iter().enumerate())
            .map(|(b, old)| (old.id, b))
            .collect();
        let ids: Vec<Option<Place>> = (self.now.iter())
            .map(|(id, _)| by_id.get(id).copied())
            .collect();
        for (n, (_, now)) in self.now.iter().enumerate() {
            if let Some(b) = ids[n]
                && says_same(&olds[b].paragraph, now)
                && !self.ids.is_unspaced(&olds[b], now)
                && !self.ids.is_changed(now.list)
            {
                self.whole[n] = Some(b);
                self.whole_of[b] = Some(n);
            }
        }
        // Between those that kept their order, the rest is matched by its
        // letters, starting from the paragraphs that have the same number.
        let pairs: Vec<(Place, Place)> = (ids.iter().enumerate())
            .filter_map(|(n, b)| Some((n, (*b)?)))
            .collect();
        let anchors = rising(&pairs);
        let in_order: HashSet<Place> = anchors.iter().map(|(n, _)| *n).collect();
        let mut clusters: Vec<(Vec<Place>, Vec<Place>)> = Vec::new();
        let mut taken: HashSet<Place> = HashSet::new();
        for (n, b) in &pairs {
            if !in_order.contains(n) {
                // One that was moved is matched by itself.
                taken.insert(*b);
                if self.whole[*n].is_none() {
                    clusters.push((vec![*b], vec![*n]));
                }
            }
        }
        let mut ends = anchors.clone();
        ends.push((self.now.len(), olds.len()));
        let mut start = (0, 0);
        for (index, end) in ends.iter().enumerate() {
            // From one to before the next; what stands before the first goes
            // with it.
            if index == 0 && !anchors.is_empty() {
                continue;
            }
            let moved = |n: &Place| ids[*n].is_none() || in_order.contains(n);
            let news = (start.0..end.0).filter(moved);
            let news: Vec<Place> = news.filter(|n| self.whole[*n].is_none()).collect();
            let gone = (start.1..end.1).filter(|b| !taken.contains(b));
            let gone: Vec<Place> = gone.filter(|b| self.whole_of[*b].is_none()).collect();
            if !news.is_empty() || !gone.is_empty() {
                clusters.push((gone, news));
            }
            start = *end;
        }
        for (gone, news) in &clusters {
            self.match_letters(gone, news);
        }
        for (_, news) in &clusters {
            for n in news {
                self.find_copies(*n);
            }
        }
        for (gone, news) in &clusters {
            // Those that have their number still come first.
            let all: HashSet<Place> = gone.iter().copied().collect();
            let own = |n: Place| ids[n].filter(|b| all.contains(b));
            let (first, others): (Vec<Place>, Vec<Place>) =
                news.iter().partition(|n| own(**n).is_some());
            for n in first.into_iter().chain(others) {
                self.find_source(n, own(n), gone);
            }
        }
    }

    /// The letters of a paragraph now, with their formatting.
    fn letters_of(&self, n: Place) -> Vec<(Letter, &'w RunProps)> {
        let runs = self.now[n].1.runs.iter();
        runs.flat_map(|run| {
            letters(&run.text, &run.props).map(|letter| match letter {
                Letter::Image(id) => (Letter::Image(self.base.canonical(id)), &run.props),
                letter => (letter, &run.props),
            })
        })
        .collect()
    }

    fn match_letters(&mut self, gone: &[Place], news: &[Place]) {
        let mut old = Vec::new();
        let mut old_places: Vec<At> = Vec::new();
        for &b in gone {
            let source = self.source(b);
            old.extend(source.letters.iter().copied().chain([Letter::End]));
            old_places.extend((0..=source.letters.len()).map(|letter| (b, letter)));
            self.kept.insert(b, vec![None; source.letters.len() + 1]);
        }
        let mut new = Vec::new();
        let mut new_places: Vec<At> = Vec::new();
        for &n in news {
            let letters = self.letters_of(n);
            new.extend(
                letters
                    .iter()
                    .map(|(letter, _)| *letter)
                    .chain([Letter::End]),
            );
            new_places.extend((0..=letters.len()).map(|letter| (n, letter)));
            self.found.insert(n, vec![None; letters.len() + 1]);
            self.letters.insert(n, letters);
        }
        for same in meant(common(&old, &new), old.len(), new.len()) {
            for i in 0..same.length {
                self.tie(new_places[same.b + i], old_places[same.a + i]);
            }
        }
        for &n in news {
            self.untie_broken(n);
        }
    }

    fn tie(&mut self, now: At, old: At) {
        if let Some(found) = self.found.get_mut(&now.0) {
            found[now.1] = Some(old);
        }
        if let Some(kept) = self.kept.get_mut(&old.0) {
            kept[old.1] = Some(now);
        }
    }

    /// Lets go of letters shown by something as a whole, such as a formula,
    /// if not all of them are there as they were.
    fn untie_broken(&mut self, n: Place) {
        let found = self.found[&n].clone();
        for (i, at) in found.iter().enumerate() {
            let Some((b, letter)) = *at else { continue };
            let source = self.source(b);
            let Some(atom) = source.atom_of.get(letter) else {
                continue;
            };
            let Part::Whole(range) = &source.atoms[*atom].part else {
                continue;
            };
            if range.len() < 2 || self.found[&n][i].is_none() {
                continue;
            }
            let first = (i + range.start).checked_sub(letter);
            let letters = &self.letters[&n];
            let of = |i: usize| letters.get(i).map(|(_, props)| edits(props));
            let is_there = first.is_some_and(|first| {
                (range.clone().zip(first..)).all(|(letter, i)| {
                    of(i) == of(first)
                        && found.get(i) == Some(&Some((b, letter)))
                        && letters.get(i).is_some_and(|(_, props)| {
                            let was = source.props(letter);
                            look(props) == look(was) && props.link == was.link
                        })
                })
            });
            if !is_there {
                self.flattened = true;
                for letter in range.clone() {
                    let now = self.kept.get_mut(&b).and_then(|kept| kept[letter].take());
                    if let Some((n, i)) = now
                        && let Some(found) = self.found.get_mut(&n)
                    {
                        found[i] = None;
                    }
                }
            }
        }
    }

    /// Finds the paragraph of the file that a changed one goes on from, and
    /// where text in it was copied from. `own` has the same number.
    fn find_source(&mut self, n: Place, own: Option<Place>, gone: &[Place]) {
        let first = self.found[&n].iter().flatten().next().map(|at| at.0);
        let copied = self.copied_paragraph(n);
        let before = || {
            let before = n.checked_sub(1)?;
            let whole = self.whole[before];
            whole.or_else(|| Some(self.from.get(&before)?.0))
        };
        let from = (own.or(first).or(copied))
            .or_else(before)
            .or_else(|| gone.first().copied());
        if let Some(from) = from {
            let is_taken = self.whole_of[from].is_some() || self.first.contains_key(&from);
            if !is_taken {
                self.first.insert(from, n);
            }
            self.from.insert(n, (from, is_taken));
        }
    }

    /// Looks for new text in the file. Text that was cut and put in somewhere
    /// else is what it was; a copy takes along all that the file says of how
    /// it looks.
    fn find_copies(&mut self, n: Place) {
        if self.find_whole(n) {
            return;
        }
        let letters = &self.letters[&n];
        let found = &self.found[&n];
        let is_new = |i: usize| {
            found[i].is_none() && matches!(letters[i].0, Letter::Char(ch) if ch != '\u{0}')
        };
        let mut i = 0;
        let mut copies = Vec::new();
        while i < letters.len() {
            if !is_new(i) {
                i += 1;
                continue;
            }
            let end = (i..letters.len())
                .find(|i| !is_new(*i))
                .unwrap_or(letters.len());
            if end - i >= MIN_COPIED {
                let text: String = (letters[i..end].iter())
                    .map(|(letter, _)| match letter {
                        Letter::Char(ch) => *ch,
                        _ => ' ',
                    })
                    .collect();
                copies.push((i, end, text));
            }
            i = end;
        }
        for (start, end, text) in copies {
            let length = end - start;
            let is_free = |(b, first): &At| self.is_free(*b, *first..first + length);
            let places = self.text.find(&text);
            let place = places.iter().find(|at| is_free(at)).or(places.first());
            let Some(&(b, first)) = place else {
                continue;
            };
            let is_free = is_free(&(b, first));
            let source = self.source(b);
            let same = (start..end).zip(first..).all(|(i, letter)| {
                letter < source.letters.len()
                    && source.props(letter).formatting() == self.letters[&n][i].1.formatting()
            });
            for (i, letter) in (start..end).zip(first..) {
                match is_free {
                    true => self.tie((n, i), (b, letter)),
                    false if same => {
                        self.like.insert((n, i), (b, letter));
                    }
                    false => {}
                }
            }
            if is_free {
                self.untie_broken(n);
            }
        }
    }

    /// Whether these letters of the file, all of them there, are not in the
    /// text any more.
    fn is_free(&self, b: Place, letters: Range<usize>) -> bool {
        let kept = self.kept.get(&b).and_then(|kept| kept.get(letters));
        kept.is_some_and(|kept| kept.iter().all(Option::is_none))
    }

    /// Finds the paragraph of the file that a new one is as a whole, or is a
    /// copy of.
    fn find_whole(&mut self, n: Place) -> bool {
        let is_new = self.found[&n].iter().all(Option::is_none);
        if !is_new || self.letters[&n].is_empty() {
            return false;
        }
        let text: String = self.now[n]
            .1
            .runs
            .iter()
            .map(|run| run.text.as_str())
            .collect();
        let places = self.text.with_text(&text);
        let count = self.letters[&n].len();
        let is_same = |weaver: &mut Self, b: Place| {
            let source = weaver.source(b);
            source.letters.len() == count
                && (source.letters.iter().zip(&weaver.letters[&n])).all(|(a, (b, _))| a == b)
        };
        let free = places
            .iter()
            .copied()
            .find(|b| self.is_free(*b, 0..count + 1));
        if let Some(b) = free.filter(|b| is_same(self, *b)) {
            for i in 0..=count {
                self.tie((n, i), (b, i));
            }
            self.untie_broken(n);
            return true;
        }
        let looks_same = |weaver: &mut Self, b: Place| {
            let source = weaver.source(b);
            (weaver.letters[&n].iter().enumerate())
                .all(|(i, (_, props))| source.props(i).formatting() == props.formatting())
        };
        let same = places
            .iter()
            .copied()
            .find(|b| is_same(self, *b) && looks_same(self, *b));
        if let Some(b) = same {
            for i in 0..count {
                self.like.insert((n, i), (b, i));
            }
        }
        same.is_some()
    }

    /// The paragraph of the file that a new one is a copy of.
    fn copied_paragraph(&self, n: Place) -> Option<Place> {
        let (b, _) = *self.like.get(&(n, 0))?;
        let (old, now) = (&self.text.paragraphs[b].paragraph, self.now[n].1);
        (old.style == now.style && old.props == now.props).then_some(b)
    }

    /// Makes the paragraphs as they are to be.
    pub fn weave(&mut self, out: &mut Out<'_, '_>) -> Result<Vec<Woven>, DocxError> {
        if self.is_same() && self.marks.before.is_empty() {
            let same = self.text.order.iter().map(|&place| Woven {
                elem: self.text.paragraphs[place].elem.clone(),
                was: Some(place),
                like: Some(place),
                is_same: true,
            });
            return Ok(same.collect());
        }
        self.place_marks();
        (0..self.now.len())
            .map(|n| match self.whole[n] {
                Some(b) if !self.found.contains_key(&n) => Ok(Woven {
                    elem: self.text.paragraphs[b].elem.clone(),
                    was: Some(b),
                    like: Some(b),
                    is_same: true,
                }),
                _ => self.paragraph(n, out),
            })
            .collect()
    }

    /// Finds the place of everything between the letters.
    fn place_marks(&mut self) {
        let mut places: Vec<Place> = (0..self.text.paragraphs.len())
            .filter(|b| marks::any(self.text.paragraphs[*b].elem))
            .collect();
        let sources: Vec<_> = places.iter().map(|b| (*b, self.source(*b))).collect();
        let marks = Marks::find(&sources, self);
        // Paragraphs that are as they were, but for a mark that goes or
        // comes, are made anew too.
        let mut moved: Vec<((Place, usize), Spot)> = Vec::new();
        let mut touched: BTreeSet<Place> = BTreeSet::new();
        for (atom, edge) in &marks.edges {
            let b = atom.0;
            if marks.gone.contains(atom) {
                touched.extend(self.whole_of[b]);
                continue;
            }
            let source = self.source(b);
            let at = source.atoms[atom.1].at;
            let is_forced = matches!(edge, Edge::Before(_) | Edge::After(_));
            if !is_forced && self.is_as_it_was((b, at)) {
                continue;
            }
            let forward = || {
                let rest = (at..=source.letters.len()).map(|letter| (b, letter));
                rest.chain(self.after(b)).find_map(|at| self.now_at(at))
            };
            let back = || {
                let rest = (0..at).rev().map(|letter| (b, letter));
                rest.chain(self.before(b)).find_map(|at| self.now_at(at))
            };
            let spot = match edge {
                Edge::Start => (forward().map(Spot::Before)).or_else(|| back().map(Spot::After)),
                Edge::End => (back().map(Spot::After)).or_else(|| forward().map(Spot::Before)),
                Edge::Before(at) => Some(Spot::Before(*at)),
                Edge::After(at) => Some(Spot::After(*at)),
            };
            if let Some(spot) = spot {
                moved.push((*atom, spot));
                let (Spot::Start(n) | Spot::Before((n, _)) | Spot::After((n, _))) = spot;
                touched.insert(n);
            }
        }
        let marked = self.marks.before.keys().chain(self.marks.after.keys());
        touched.extend(marked.map(|(n, _)| *n));
        for n in touched {
            if let Some(b) = self.whole[n]
                && !self.found.contains_key(&n)
            {
                self.open(n, b);
            }
        }
        places = (0..self.text.paragraphs.len())
            .filter(|b| self.kept.contains_key(b))
            .collect();
        let moved: HashMap<(Place, usize), Spot> = moved.into_iter().collect();
        self.unlinked = marks.unlinked;
        self.edit_marks(marks.fields);
        self.loosen(&places);
        for b in places {
            let source = self.source(b);
            let is_left = (0..=source.letters.len()).any(|letter| self.is_kept((b, letter)));
            let home = self.home(b);
            for (index, atom) in source.atoms.iter().enumerate() {
                let spot = match &atom.part {
                    Part::Text(_) | Part::Whole(_) => continue,
                    Part::With(letter) => self.now_at((b, *letter)).map(Spot::After),
                    Part::Unknown if marks.gone.contains(&(b, index)) => None,
                    Part::Unknown => match moved.get(&(b, index)) {
                        Some(spot) => Some(*spot),
                        None if self.goes_with_change(b, atom) => None,
                        None => self.spot(b, atom, is_left, home),
                    },
                };
                if let Some(spot) = spot {
                    self.spots.entry(spot).or_default().push((b, index));
                }
            }
        }
    }

    /// Whether a letter still follows the one that was before it, but for
    /// new text.
    fn is_as_it_was(&self, (b, letter): At) -> bool {
        let Some((n, i)) = self.now_at((b, letter)) else {
            return false;
        };
        let from = match letter.checked_sub(1) {
            Some(before) => match self.now_at((b, before)) {
                Some((m, j)) if m == n && j < i => j + 1,
                _ => return false,
            },
            None if self.home(b) == Some(n) => 0,
            None => return false,
        };
        let found = self.found.get(&n);
        found.is_none_or(|found| found[from..i].iter().all(Option::is_none))
    }

    /// The letters of the paragraphs after one.
    fn after(&self, b: Place) -> impl Iterator<Item = At> + '_ {
        (b + 1..self.text.paragraphs.len()).flat_map(|b| self.places(b))
    }

    fn before(&self, b: Place) -> impl Iterator<Item = At> + '_ {
        (0..b).rev().flat_map(|b| self.places(b).rev())
    }

    /// The letters of a paragraph; of one that is as it was, only the first
    /// and the last, since all of them are there.
    fn places(&self, b: Place) -> impl DoubleEndedIterator<Item = At> + use<> {
        let count = match self.kept.get(&b) {
            Some(kept) => kept.len(),
            None => self.text.paragraphs[b].letters() + 1,
        };
        (0..count).map(move |letter| (b, letter))
    }

    /// Takes a paragraph that is as it was apart, letter by letter.
    fn open(&mut self, n: Place, b: Place) {
        let source = self.source(b);
        let letters = self.letters_of(n);
        let count = letters.len().min(source.letters.len());
        let same = |place: Place| (0..=count).map(|letter| Some((place, letter))).collect();
        self.letters.insert(n, letters);
        self.found.insert(n, same(b));
        self.kept.insert(b, same(n));
        self.from.insert(n, (b, false));
        self.first.insert(b, n);
    }

    /// The paragraph now that goes on from one of the file.
    fn home(&self, b: Place) -> Option<Place> {
        let first = self.first.get(&b).copied();
        first.or_else(|| self.places(b).find_map(|at| self.now_at(at)).map(|at| at.0))
    }

    /// Where something Kernova does not know goes: after the last letter
    /// before it that is still there. What stood among letters that are all
    /// gone goes with them.
    fn spot(&self, b: Place, atom: &Atom<'_>, is_left: bool, home: Option<Place>) -> Option<Spot> {
        if !is_left {
            return None;
        }
        let is_gone = |letter: usize| !self.is_kept((b, letter));
        if atom.at > 0 && is_gone(atom.at - 1) && is_gone(atom.at) {
            return None;
        }
        let before = (0..atom.at)
            .rev()
            .find_map(|letter| self.now_at((b, letter)));
        (before.map(Spot::After)).or_else(|| home.map(Spot::Start))
    }

    /// The number of a look.
    fn look(&mut self, props: &RunProps) -> usize {
        let look = look(props);
        let known = self.looks.iter().position(|known| *known == look);
        known.unwrap_or_else(|| {
            self.looks.push(look);
            self.looks.len() - 1
        })
    }

    /// Makes a paragraph that changed.
    fn paragraph(&mut self, n: Place, out: &mut Out<'_, '_>) -> Result<Woven, DocxError> {
        let from = self.from.get(&n).copied();
        let mut elem = match from {
            Some((b, _)) => {
                let source = self.text.paragraphs[b].elem;
                let mut shell = source.clone();
                shell.items_mut().retain(|item| item.is("w:pPr"));
                shell
            }
            None => Elem::new(self.text.scope(), "w:p"),
        };
        if from.is_some_and(|(_, is_second)| is_second) {
            as_second(&mut elem);
        }
        let now = self.now[n].1;
        let nothing = (StyleId::NORMAL, ParagraphProps::default());
        let was = match from {
            Some((b, _)) => self.base.said(&self.text.paragraphs[b], now, self.ids),
            None => Said {
                format: Format {
                    style: &nothing.0,
                    props: &nothing.1,
                    list: None,
                },
                mark: [None, None],
                before: None,
            },
        };
        // A second one has nothing of the mark that ended the first.
        let was = match from {
            Some((_, true)) => Said {
                mark: [None, None],
                before: None,
                ..was
            },
            _ => was,
        };
        let before = from.map(|(b, _)| &self.text.paragraphs[b]);
        let says = self.base.says(before, now, self.ids);
        respace(&mut elem, was, says, self.ids);

        let leaves = self.leaves(n, out)?;
        let items = self.assemble(&leaves, 0, out)?;
        elem.items_mut().extend(items);
        Ok(Woven {
            elem,
            was: from.filter(|(_, is_second)| !is_second).map(|(b, _)| b),
            like: from.map(|(b, _)| b),
            is_same: false,
        })
    }

    /// What a paragraph holds, in order.
    fn leaves(&mut self, n: Place, out: &mut Out<'_, '_>) -> Result<Vec<Leaf>, DocxError> {
        let letters = self.letters[&n].clone();
        let found = self.found[&n].clone();
        let origins = self.origins(n, &letters, &found);
        self.keep_marks_out(n, &found);
        let mut leaves: Vec<Leaf> = Vec::new();
        for atom in self.spots.remove(&Spot::Start(n)).unwrap_or_default() {
            leaves.push(self.kept_leaf(atom));
        }
        let mut text: Option<Writing> = None;
        // What stands after the last letter that stayed, until the next.
        let mut waiting: Vec<(Place, usize)> = Vec::new();
        let first_kept = found[..letters.len()].iter().position(Option::is_some);
        let mut emitted = 0;
        for (i, (letter, props)) in letters.iter().enumerate() {
            let is_new = found[i].is_none();
            if is_new {
                // New text at the end of a field goes behind it: the field
                // would take it along when it is worked out again. All else
                // that waits comes behind the new text.
                let is_first = i == 0 || found[i - 1].is_some();
                let is_inside = |weaver: &Self| {
                    let link = props.link.as_ref();
                    let before = origins[i].map(|at| weaver.link_of(at));
                    link.is_some() && before.flatten() == link
                };
                if is_first && !is_inside(self) {
                    let end = waiting.iter().rposition(|atom| self.is_field_end(*atom));
                    if let Some(end) = end {
                        self.finish(&mut text, &mut leaves);
                        let rest = waiting.split_off(end + 1);
                        for atom in std::mem::replace(&mut waiting, rest) {
                            leaves.push(self.kept_leaf(atom));
                        }
                    }
                }
            } else if !waiting.is_empty() {
                self.finish(&mut text, &mut leaves);
                for atom in waiting.drain(..) {
                    leaves.push(self.kept_leaf(atom));
                }
            }
            if let Some(marks) = self.marks.before.remove(&(n, i)) {
                self.finish(&mut text, &mut leaves);
                let chain = self.around(props, found[i], origins[i], n);
                put_marks(marks, &chain, &mut leaves);
            }
            if !is_new {
                let more = self.spots.remove(&Spot::Before((n, i))).unwrap_or_default();
                if !more.is_empty() {
                    self.finish(&mut text, &mut leaves);
                }
                for atom in more {
                    leaves.push(self.kept_leaf(atom));
                }
            } else if let Some(first) = first_kept.filter(|first| i == 0 && *first > 0) {
                // Before all else in the paragraph, but behind the marks
                // that start there, and in a field if it is the same link.
                let link = found[first].and_then(|at| self.link_of(at));
                let is_inside = link.is_some() && link == props.link.as_ref();
                self.flush_marks(Spot::Before((n, first)), is_inside, &mut leaves);
            }
            // A newly inserted equation, citation or note is one object.
            // An unchanged one takes the original XML path below.
            if i >= emitted
                && is_new
                && props.content().is_some()
                && props.image.is_none()
                && (i == 0 || !std::ptr::eq(letters[i - 1].1, *props))
            {
                let count = letters[i..]
                    .iter()
                    .take_while(|(_, p)| std::ptr::eq(*p, *props))
                    .count();
                if found[i..i + count].iter().all(Option::is_none) {
                    let label: String = letters[i..i + count]
                        .iter()
                        .filter_map(|(letter, _)| {
                            if let Letter::Char(c) = letter {
                                Some(*c)
                            } else {
                                None
                            }
                        })
                        .collect();
                    let run = kernova_document::Run::styled(label, (*props).clone());
                    if let Some(elem) = out.scholar(&run, self.text.scope())? {
                        self.finish(&mut text, &mut leaves);
                        let chain = self.around(props, found[i], origins[i], n);
                        leaves.push(Leaf {
                            chain,
                            item: elem.into(),
                            atom: None,
                        });
                        emitted = i + count;
                    }
                }
            }
            if i >= emitted {
                self.letter(
                    n,
                    *letter,
                    props,
                    found[i],
                    origins[i],
                    &mut text,
                    &mut leaves,
                    out,
                )?;
            }
            if !is_new {
                waiting = self.spots.remove(&Spot::After((n, i))).unwrap_or_default();
                // The rest of a field follows at once.
                let with = waiting
                    .iter()
                    .take_while(|atom| self.is_with(**atom))
                    .count();
                if with > 0 {
                    self.finish(&mut text, &mut leaves);
                    if let Some(at) = found[i] {
                        for atom in waiting.drain(..with) {
                            leaves.push(self.with_leaf(atom, props, at));
                        }
                    }
                }
            }
            if let Some(marks) = self.marks.after.remove(&(n, i)) {
                self.finish(&mut text, &mut leaves);
                let chain = self.around(props, found[i], origins[i], n);
                put_marks(marks, &chain, &mut leaves);
            }
        }
        self.finish(&mut text, &mut leaves);
        let end = (n, letters.len());
        let rest = self.spots.remove(&Spot::Before(end)).unwrap_or_default();
        let last = self.spots.remove(&Spot::After(end)).unwrap_or_default();
        for atom in waiting.into_iter().chain(rest).chain(last) {
            leaves.push(self.kept_leaf(atom));
        }
        for marks in [&mut self.marks.before, &mut self.marks.after] {
            put_marks(marks.remove(&end).unwrap_or_default(), &[], &mut leaves);
        }
        for leaf in &mut leaves {
            if leaf.atom.is_none() {
                self.reword_in(&leaf.chain, &mut leaf.item);
            }
        }
        Ok(leaves)
    }

    /// Moves the new marks that stand within something of several letters,
    /// such as a formula, to before or behind it.
    fn keep_marks_out(&mut self, n: Place, found: &[Option<At>]) {
        let places = |marks: &HashMap<At, Vec<Elem>>| -> Vec<usize> {
            let own = marks.keys().filter(|(place, _)| *place == n);
            own.map(|(_, i)| *i).collect()
        };
        let (starts, ends) = (places(&self.marks.before), places(&self.marks.after));
        let mut within = |i: usize| {
            let (b, letter) = (*found.get(i)?)?;
            let source = self.source(b);
            match &source.atoms[*source.atom_of.get(letter)?].part {
                Part::Whole(range) if range.len() > 1 => Some((letter, range.clone())),
                _ => None,
            }
        };
        let mut before = Vec::new();
        for i in starts {
            if let Some((letter, range)) = within(i).filter(|(letter, range)| *letter > range.start)
            {
                before.push((i, i.saturating_sub(letter - range.start)));
            }
        }
        let mut after = Vec::new();
        for i in ends {
            if let Some((letter, range)) =
                within(i).filter(|(letter, range)| letter + 1 < range.end)
            {
                after.push((i, i + range.end - 1 - letter));
            }
        }
        for (marks, moves) in [
            (&mut self.marks.before, before),
            (&mut self.marks.after, after),
        ] {
            for (from, to) in moves {
                let moved = marks.remove(&(n, from)).unwrap_or_default();
                marks.entry((n, to)).or_default().extend(moved);
            }
        }
    }

    /// The elements around the runs a letter is in.
    fn around(
        &mut self,
        props: &RunProps,
        found: Option<At>,
        origin: Option<At>,
        n: Place,
    ) -> Vec<Wrap> {
        let mut chain = self.chain_of(props, found, origin, n, true);
        let run = chain.iter().position(|wrap| self.is_run(wrap));
        chain.truncate(run.unwrap_or(chain.len()));
        chain
    }

    /// The letter of the file that each letter takes after: itself, the one
    /// it was copied from, or its neighbour.
    fn origins(
        &self,
        n: Place,
        letters: &[(Letter, &RunProps)],
        found: &[Option<At>],
    ) -> Vec<Option<At>> {
        let mut origins: Vec<Option<At>> = (0..letters.len())
            .map(|i| found[i].or_else(|| self.like.get(&(n, i)).copied()))
            .collect();
        let mut last = None;
        for origin in &mut origins {
            match origin {
                Some(_) => last = *origin,
                None => *origin = last,
            }
        }
        let first = origins.iter().flatten().next().copied().or_else(|| {
            // An empty paragraph's text takes after what was in it, or in
            // the one it goes on from.
            let (b, _) = self.from.get(&n)?;
            let count = self.text.paragraphs[*b].letters();
            (count > 0).then_some((*b, 0))
        });
        for origin in &mut origins {
            *origin = origin.or(first);
        }
        origins
    }

    fn link_of(&self, (b, letter): At) -> Option<&String> {
        let source = self.sources[b].as_ref()?;
        source.props(letter).link.as_ref()
    }

    fn is_with(&self, (b, atom): (Place, usize)) -> bool {
        let source = self.sources[b].as_ref();
        source.is_some_and(|source| matches!(source.atoms[atom].part, Part::With(_)))
    }

    fn is_field_end(&self, (b, atom): (Place, usize)) -> bool {
        let source = self.sources[b].as_ref();
        source.is_some_and(|source| marks::ends_field(source.atoms[atom].item))
    }

    /// Puts down the marks that stand first at a spot, up to a field or
    /// `with_field`.
    fn flush_marks(&mut self, spot: Spot, with_field: bool, leaves: &mut Vec<Leaf>) {
        let atoms = self.spots.remove(&spot).unwrap_or_default();
        let starts_field = |(b, atom): &(Place, usize)| {
            let source = self.sources[*b].as_ref();
            source.is_some_and(|source| marks::is_field_mark(source.atoms[*atom].item))
        };
        let field = atoms.iter().position(starts_field);
        let count = field.filter(|_| !with_field).unwrap_or(atoms.len());
        for atom in &atoms[..count] {
            leaves.push(self.kept_leaf(*atom));
        }
        if count < atoms.len() {
            self.spots.insert(spot, atoms[count..].to_vec());
        }
    }

    /// Something that is as it was, but for the tracked changes that it is
    /// in.
    fn kept_leaf(&mut self, (b, index): (Place, usize)) -> Leaf {
        let leaf = self.own_leaf((b, index));
        let source = self.source(b);
        let atom = &source.atoms[index];
        if atom.part != Part::Unknown {
            return leaf;
        }
        let chain = self.chain_of_mark(b, index);
        leaf.within(chain)
    }

    /// Something in the elements it was in.
    fn own_leaf(&mut self, (b, index): (Place, usize)) -> Leaf {
        let source = self.source(b);
        let atom = &source.atoms[index];
        let own = |place: &usize| Wrap::Own(b, *place);
        Leaf {
            chain: atom.chain.iter().map(own).collect(),
            item: atom.item.clone(),
            atom: Some((b, index)),
        }
    }

    /// What goes along with a letter that looks as `props` say now.
    fn with_leaf(&mut self, (b, index): (Place, usize), props: &RunProps, at: At) -> Leaf {
        let source = self.source(b);
        let chain = self.chain(
            props,
            Some(at),
            &source.atoms[index].chain,
            (b, at.1),
            false,
            true,
        );
        let mut leaf = self.kept_leaf((b, index)).within(chain);
        self.restyle_leaf(&mut leaf, source.props(at.1), props);
        leaf
    }

    /// Makes the runs in a leaf look otherwise.
    fn restyle_leaf(&mut self, leaf: &mut Leaf, was: &RunProps, now: &RunProps) {
        if look(was) != look(now)
            && let Item::Elem(elem) = &mut leaf.item
            && elem.any(&|inner| inner.is("w:r"))
        {
            elem.walk_mut(&mut |inner| {
                if inner.is("w:r") {
                    restyle(inner, was, now, self.ids);
                }
            });
            leaf.atom = None;
        }
    }

    /// Puts down one letter.
    #[allow(clippy::too_many_arguments)]
    fn letter(
        &mut self,
        n: Place,
        letter: Letter,
        props: &RunProps,
        found: Option<At>,
        origin: Option<At>,
        text: &mut Option<Writing>,
        leaves: &mut Vec<Leaf>,
        out: &mut Out<'_, '_>,
    ) -> Result<(), DocxError> {
        let symbol = self.symbol(letter, props, found.or(origin));
        let chain = self.chain_of(props, found, origin, n, symbol != Symbol::Other);
        let own = found.map(|(b, letter)| (b, letter, self.source(b)));
        // A change to a phonetic guide replaces just the ruby child. Keep
        // the enclosing run, so unknown attributes, links and changes survive.
        if let Letter::Char(ch) = letter {
            fn ruby(properties: &RunProps) -> Option<&str> {
                properties
                    .typography
                    .as_ref()?
                    .ruby
                    .as_deref()
                    .filter(|s| !s.is_empty())
            }
            let last = own.as_ref().and_then(|(_, at, s)| ruby(s.props(*at)));
            if ruby(props) != last {
                if let Some(reading) = ruby(props) {
                    self.finish(text, leaves);
                    let elem = super::props::made(self.text.scope(), "w:ruby", |w| {
                        crate::export::write_ruby(w, reading, &ch.to_string(), props, None)
                    });
                    leaves.push(Leaf {
                        chain,
                        item: elem.into(),
                        atom: None,
                    });
                } else {
                    self.write(text, leaves, chain, ch, None);
                }
                return Ok(());
            }
        }
        if let Some((b, at, source)) = &own {
            let index = source.atom_of[*at];
            match &source.atoms[index].part {
                Part::Whole(_) if symbol == Symbol::Other => {}
                Part::Whole(_)
                    if Self::is_field_cut(source.atoms[index].item, source.props(*at), props) => {}
                Part::Whole(range) => {
                    self.finish(text, leaves);
                    if *at != range.start {
                        // It came with the first.
                        return Ok(());
                    }
                    let mut leaf = self.kept_leaf((*b, index)).within(chain);
                    self.restyle_leaf(&mut leaf, source.props(*at), props);
                    if source.props(*at).content() != props.content()
                        && let Some(kernova_document::scholar::Content::Note { end, spans }) =
                            props.content()
                        && let Item::Elem(elem) = &leaf.item
                    {
                        out.revise_note(elem, *end, spans)?;
                    }
                    if let (Some(was), Some(now)) = (source.props(*at).picture(), props.picture())
                        && let Item::Elem(elem) = &mut leaf.item
                        && (!is_same_size(&was, &now)
                            || was.placement != now.placement
                            || source.props(*at).wrap_polygon != props.wrap_polygon)
                    {
                        if !is_same_size(&was, &now) {
                            super::objects::resize(elem, &was, &now);
                        }
                        if was.placement != now.placement
                            || source.props(*at).wrap_polygon != props.wrap_polygon
                        {
                            super::objects::reframe(
                                elem,
                                &now,
                                props.wrap_polygon.as_deref(),
                                out.now,
                            );
                        }
                        leaf.atom = None;
                    }
                    leaves.push(leaf);
                    return Ok(());
                }
                Part::Text(range) => {
                    let Letter::Char(ch) = letter else {
                        return Ok(());
                    };
                    let whole = (*b, index, range.clone());
                    self.write(text, leaves, chain, ch, Some((*at, whole)));
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Symbol::Same((b, index)) = symbol {
            self.finish(text, leaves);
            let mut leaf = self.kept_leaf((b, index)).within(chain);
            leaf.atom = None;
            leaves.push(leaf);
            return Ok(());
        }
        match letter {
            Letter::Char(ch) if !matches!(ch, '\n' | '\t' | '\u{c}' | '\u{e}' | '\r') => {
                self.write(text, leaves, chain, ch, None);
            }
            Letter::End => {}
            Letter::Char(ch) => {
                self.finish(text, leaves);
                let scope = self.text.scope();
                let elem = match ch {
                    '\t' => Elem::new(scope, "w:tab"),
                    '\u{e}' => Elem::new(scope, "w:br").with("w:type", "column"),
                    '\u{c}' => Elem::new(scope, "w:br").with("w:type", "page"),
                    '\n' => Elem::new(scope, "w:br"),
                    _ => return Ok(()),
                };
                leaves.push(Leaf {
                    chain,
                    item: elem.into(),
                    atom: None,
                });
            }
            Letter::Image(id) => {
                self.finish(text, leaves);
                let Some(image) = props.picture() else {
                    return Ok(());
                };
                let mut chain = chain;
                let item = match self.copy_of(id, image, props, out)? {
                    Some((is_in_run, item)) => {
                        // A picture is in a run, or stands beside the runs.
                        if !is_in_run {
                            chain.pop();
                        }
                        item
                    }
                    None => match out.new_drawing(
                        self.text.scope(),
                        image,
                        props.wrap_polygon.as_deref(),
                    )? {
                        Some(elem) => elem.into(),
                        None => return Ok(()),
                    },
                };
                leaves.push(Leaf {
                    chain,
                    item,
                    atom: None,
                });
            }
            Letter::Field(field) => {
                self.finish(text, leaves);
                let mut chain = chain;
                if chain.last().is_some_and(|wrap| self.is_run(wrap)) {
                    chain.pop();
                }
                for elem in super::objects::field(self.text.scope(), field, props, self.ids) {
                    leaves.push(Leaf {
                        chain: chain.clone(),
                        item: elem.into(),
                        atom: None,
                    });
                }
            }
        }
        Ok(())
    }

    /// The element that shows a picture of the file somewhere else, made
    /// for being there twice, and whether it stands in a run.
    fn copy_of(
        &mut self,
        id: ImageId,
        now: InlineImage,
        props: &RunProps,
        out: &mut Out<'_, '_>,
    ) -> Result<Option<(bool, Item)>, DocxError> {
        let Some((text, b, letter)) = self.base.shows(id, self.text.index) else {
            return Ok(None);
        };
        let source = Source::new(text.paragraphs[b].elem, &text.paragraphs[b].pieces);
        let Some(atom) = source.atom_of.get(letter).map(|atom| &source.atoms[*atom]) else {
            return Ok(None);
        };
        let Item::Elem(elem) = atom.item else {
            return Ok(None);
        };
        let Some(was) = source.props(letter).picture() else {
            return Ok(None);
        };
        let inline = (atom.chain.last())
            .and_then(|place| source.around.get(place))
            .is_some_and(|(around, _)| around.is("w:r"));
        // One that a cut took away can come back as it was.
        let is_elsewhere = text.index != self.text.index || self.is_kept((b, letter));
        let there = self.text.scope();
        let Some(mut copy) = out.copy_object(elem, text.part, is_elsewhere, there)? else {
            return Ok(None);
        };
        if !is_same_size(&was, &now) {
            super::objects::resize(&mut copy, &was, &now);
        }
        if was.placement != now.placement || source.props(letter).wrap_polygon != props.wrap_polygon
        {
            super::objects::reframe(&mut copy, &now, props.wrap_polygon.as_deref(), out.now);
        }
        Ok(Some((inline, copy.into())))
    }

    /// What a letter is to the `w:sym` that it is or takes after.
    fn symbol(&mut self, letter: Letter, props: &RunProps, at: Option<At>) -> Symbol {
        let Some((b, old)) = at else {
            return Symbol::None;
        };
        let source = self.source(b);
        let index = source.atom_of[old];
        let atom = &source.atoms[index];
        if !atom.item.is("w:sym") {
            return Symbol::None;
        }
        let is_same = source.letters.get(old) == Some(&letter)
            && source.props(old).font_family == props.font_family;
        match is_same {
            true => Symbol::Same((b, index)),
            false => Symbol::Other,
        }
    }

    /// What goes around a letter of the paragraph `n`. The font of a symbol
    /// is not that of its run, so what is one no more, as `has_font` tells,
    /// is in a new one.
    fn chain_of(
        &mut self,
        props: &RunProps,
        found: Option<At>,
        origin: Option<At>,
        n: Place,
        has_font: bool,
    ) -> Vec<Wrap> {
        let Some((b, letter)) = origin else {
            let now = self.look(props);
            let link = link(props).map(Wrap::Link);
            let mut chain: Vec<Wrap> = link.into_iter().chain([Wrap::Run(None, 0, now)]).collect();
            let new = edits(props).map(|edit| edit.cloned().map(Rc::new));
            self.put_edits(&mut chain, new);
            return chain;
        };
        // Text that was copied from elsewhere, or takes after text that is
        // gone, has only its look from there.
        let is_foreign = found.is_none() && !self.now_at((b, letter)).is_some_and(|at| at.0 == n);
        let source = self.source(b);
        let around = &source.atoms[source.atom_of[letter]].chain;
        self.chain(props, found, around, (b, letter), is_foreign, has_font)
    }

    /// The same, where the letter takes after one of the file at `at`, in
    /// the elements `around`.
    fn chain(
        &mut self,
        props: &RunProps,
        found: Option<At>,
        around: &[usize],
        (b, letter): At,
        is_foreign: bool,
        has_font: bool,
    ) -> Vec<Wrap> {
        let source = self.source(b);
        let was_props = source.props(letter);
        let (was, now) = (self.look(was_props), self.look(props));
        let is_same_link = was_props.link == props.link;
        let mut linked = false;
        let mut chain = Vec::new();
        let mut run = None;
        // The changes that are not said to be around it yet. What was not
        // where its letter is need not be there now.
        let (old, new) = (edits(was_props), edits(props));
        let mut missing: Edits = [0, 1].map(|side| {
            let is_said = found.is_some() && old[side] == new[side];
            new[side].filter(|_| !is_said).cloned().map(Rc::new)
        });
        for place in around {
            match source.around[place].0.name() {
                "w:r" if has_font => run = Some((b, *place)),
                "w:r" => {}
                "w:hyperlink" if !is_same_link => {}
                "w:hyperlink" if !is_foreign => {
                    linked = true;
                    chain.push(Wrap::Own(b, *place));
                }
                _ if is_foreign => {}
                name if let Some(side) = side_of(name) => {
                    let side = side as usize;
                    if old[side] != new[side] {
                        continue;
                    }
                    if self.loose.contains(&(b, *place)) {
                        missing[side] = new[side].cloned().map(Rc::new);
                    } else {
                        missing[side] = None;
                        chain.push(Wrap::Own(b, *place));
                    }
                }
                _ => chain.push(Wrap::Own(b, *place)),
            }
        }
        let by_field = is_same_link && !is_foreign && !self.unlinked.contains(&(b, letter));
        if !linked
            && !by_field
            && let Some(link) = link(props)
        {
            // A change that is being tracked is inside a link, not around it.
            let tracked = chain.iter().position(|wrap| self.side(wrap).is_some());
            chain.insert(tracked.unwrap_or(chain.len()), Wrap::Link(link));
        }
        self.put_edits(&mut chain, missing);
        match run {
            Some((b, place)) if was == now => chain.push(Wrap::Own(b, place)),
            Some(run) => chain.push(Wrap::Run(Some(run), was, now)),
            // A formula is in no run, and neither are the parts of a field.
            None if found.is_some() && has_font => {}
            None => chain.push(Wrap::Run(None, 0, now)),
        }
        chain
    }

    /// Puts what a paragraph holds into the elements around it.
    fn assemble(
        &mut self,
        leaves: &[Leaf],
        depth: usize,
        out: &mut Out<'_, '_>,
    ) -> Result<Vec<Item>, DocxError> {
        let mut items = Vec::new();
        let mut rest = leaves;
        while let Some(first) = rest.first() {
            let Some(wrap) = first.chain.get(depth) else {
                items.push(first.item.clone());
                rest = &rest[1..];
                continue;
            };
            let count = (rest.iter())
                .take_while(|leaf| leaf.chain.get(depth) == Some(wrap))
                .count();
            let (inside, after) = rest.split_at(count);
            rest = after;
            if let Wrap::Own(b, place) = wrap {
                let source = self.source(*b);
                let (elem, atoms) = &source.around[place];
                let is_whole = inside.len() == atoms.len()
                    && (inside.iter().zip(atoms.clone()))
                        .all(|(leaf, atom)| leaf.atom == Some((*b, atom)));
                if is_whole {
                    items.push((*elem).clone().into());
                    continue;
                }
                // An element that held text and holds none now goes.
                let shows = |atom: &Atom<'_>| matches!(atom.part, Part::Text(_) | Part::Whole(_));
                let had = source.atoms[atoms.clone()].iter().any(shows);
                let has = inside.iter().any(|leaf| match leaf.atom {
                    None => true,
                    Some((b, atom)) => self.source(b).atoms.get(atom).is_some_and(shows),
                });
                if had && !has && !elem.is("w:r") {
                    let inner = self.assemble(inside, depth + 1, out)?;
                    items.extend(inner);
                    continue;
                }
            }
            let inner = self.assemble(inside, depth + 1, out)?;
            let mut shell = self.shell(wrap, out)?;
            // Alternatives to what changed would no longer say the same.
            shell.items_mut().extend(inner);
            items.push(shell.into());
        }
        Ok(items)
    }

    /// An element around others, without them.
    fn shell(&mut self, wrap: &Wrap, out: &mut Out<'_, '_>) -> Result<Elem, DocxError> {
        let scope = self.text.scope().clone();
        let empty = |weaver: &mut Self, (b, place): (Place, usize)| {
            let source = weaver.source(b);
            let mut shell = source.around[&place].0.clone();
            shell.items_mut().retain(|item| {
                item.as_elem()
                    .is_some_and(|elem| super::atoms::is_head(elem.name()))
            });
            shell
        };
        Ok(match wrap {
            Wrap::Own(b, place) => empty(self, (*b, *place)),
            Wrap::Run(from, was, now) => {
                let mut run = match from {
                    Some(from) => empty(self, *from),
                    None => Elem::new(&scope, "w:r"),
                };
                restyle(&mut run, &self.looks[*was], &self.looks[*now], self.ids);
                run
            }
            Wrap::Edit(side, edit) => edit_elem(&self.scope, &SIDES[*side as usize], edit),
            Wrap::Link(target) => {
                let link = Elem::new(&scope, "w:hyperlink");
                match target.strip_prefix('#') {
                    Some(anchor) => link.with("w:anchor", anchor),
                    None => link.with("r:id", out.link(target)?),
                }
            }
        })
    }
}

impl marks::Letters for Weaver<'_, '_> {
    fn now_at(&self, (b, letter): At) -> Option<At> {
        match self.kept.get(&b) {
            Some(kept) => *kept.get(letter)?,
            None => Some((self.whole_of[b]?, letter)),
        }
    }

    fn is_one_link(&self, from: At, to: At) -> bool {
        let cell = self.now[from.0].1.cell;
        let mut link: Option<Option<&String>> = None;
        (from.0..=to.0).all(|n| {
            let letters = self.letters_of(n);
            let count = letters.len();
            let start = if n == from.0 { from.1 } else { 0 };
            let end = if n == to.0 { to.1 + 1 } else { count };
            self.now[n].1.cell == cell
                && letters[start.min(count)..end.min(count)]
                    .iter()
                    .all(|(_, props)| {
                        *link.get_or_insert(props.link.as_ref()) == props.link.as_ref()
                    })
        })
    }

    fn is_relinked(&self, at: At) -> bool {
        let Some((n, i)) = self.now_at(at) else {
            return false;
        };
        let now = self.letters.get(&n).and_then(|letters| letters.get(i));
        now.is_some_and(|(_, props)| props.link.as_ref() != self.link_of(at))
    }

    fn count(&self, paragraph: usize) -> usize {
        self.text.paragraphs[paragraph].letters()
    }
}

/// Where in the file text is from: its paragraph, its atom, and the letters
/// of that.
type Origin = (Place, usize, Range<usize>);

/// Text that is being put together.
struct Writing {
    chain: Vec<Wrap>,
    text: String,
    /// The text of the file it goes on in: its paragraph, its atom, and its
    /// letters.
    of: Option<Origin>,
    /// The letters it has of that, if it has nothing else.
    kept: Option<Range<usize>>,
}

impl Weaver<'_, '_> {
    /// Adds a letter to the text being written; `kept` tells which letter of
    /// which text of the file it is.
    fn write(
        &mut self,
        text: &mut Option<Writing>,
        leaves: &mut Vec<Leaf>,
        chain: Vec<Wrap>,
        ch: char,
        kept: Option<(usize, Origin)>,
    ) {
        let goes_on = text.as_ref().is_some_and(|text| {
            text.chain == chain
                && match (&kept, &text.of) {
                    (Some((_, (b, atom, _))), Some((of_b, of_atom, _))) => {
                        (b, atom) == (of_b, of_atom)
                    }
                    _ => true,
                }
        });
        if !goes_on {
            self.finish(text, leaves);
        }
        let writing = text.get_or_insert_with(|| Writing {
            chain,
            text: String::new(),
            of: None,
            kept: Some(0..0),
        });
        writing.text.push(ch);
        writing.kept = match (writing.kept.take(), &kept) {
            (Some(range), Some((letter, _))) if range.is_empty() && writing.of.is_none() => {
                Some(*letter..letter + 1)
            }
            (Some(range), Some((letter, _))) if range.end == *letter => {
                Some(range.start..letter + 1)
            }
            _ => None,
        };
        if let Some((_, of)) = kept {
            writing.of.get_or_insert(of);
        }
    }

    /// Puts down the text being written.
    fn finish(&mut self, text: &mut Option<Writing>, leaves: &mut Vec<Leaf>) {
        let Some(writing) = text.take() else { return };
        if let (Some((b, atom, all)), Some(kept)) = (&writing.of, &writing.kept)
            && kept == all
        {
            let leaf = self.kept_leaf((*b, *atom));
            leaves.push(leaf.within(writing.chain));
            return;
        }
        let mut elem = match &writing.of {
            Some((b, atom, _)) => match self.source(*b).atoms[*atom].item {
                Item::Elem(elem) => elem.clone(),
                _ => Elem::new(self.text.scope(), "w:t"),
            },
            None => Elem::new(self.text.scope(), "w:t"),
        };
        elem.set_text(&writing.text);
        if writing.text.trim() != writing.text {
            elem.set_attr("xml:space", "preserve");
        }
        leaves.push(Leaf {
            chain: writing.chain,
            item: elem.into(),
            atom: None,
        });
    }
}

fn put_marks(marks: Vec<Elem>, chain: &[Wrap], leaves: &mut Vec<Leaf>) {
    leaves.extend(marks.into_iter().map(|mark| Leaf {
        chain: chain.to_vec(),
        item: mark.into(),
        atom: None,
    }));
}

/// The address text links to, if it is one.
fn link(props: &RunProps) -> Option<String> {
    let link = props.link.as_deref().map(str::trim);
    let link = link.filter(|link| !link.is_empty() && *link != "#");
    link.map(str::to_owned)
}

fn is_same_size(a: &InlineImage, b: &InlineImage) -> bool {
    a.width == b.width && a.height == b.height
}

/// Whether a paragraph says what it did, whichever cell and section it is
/// in.
fn says_same(was: &Paragraph, now: &Paragraph) -> bool {
    was.style == now.style
        && was.props == now.props
        && was.list == now.list
        && was.tracked == now.tracked
        && was.runs == now.runs
}

/// The longest run of pairs that rise on both sides.
pub(super) fn rising(pairs: &[(Place, Place)]) -> Vec<(Place, Place)> {
    // The last pair of the best run of each length, and the pair before
    // each.
    let mut best: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(pairs.len());
    for (index, (_, b)) in pairs.iter().enumerate() {
        let length = best.partition_point(|last| pairs[*last].1 < *b);
        before.push(length.checked_sub(1).map(|length| best[length]));
        match best.get_mut(length) {
            Some(last) => *last = index,
            None => best.push(index),
        }
    }
    let mut run = Vec::new();
    let mut next = best.last().copied();
    while let Some(index) = next {
        run.push(pairs[index]);
        next = before[index];
    }
    run.reverse();
    run
}

/// Takes off a copy of a paragraph what there can be only one of.
pub(super) fn as_second(elem: &mut Elem) {
    elem.remove_attr("w14:paraId");
    elem.remove_attr("w14:textId");
    if let Some(props) = elem.child_mut("w:pPr") {
        props.remove("w:sectPr");
    }
    forget_changes(elem);
}

/// Takes off a paragraph what is said of changes to it as a whole.
pub(super) fn forget_changes(elem: &mut Elem) {
    if let Some(props) = elem.child_mut("w:pPr") {
        props.remove("w:pPrChange");
        if let Some(mark) = props.child_mut("w:rPr") {
            for name in ["w:ins", "w:del", "w:moveFrom", "w:moveTo"] {
                mark.remove(name);
            }
        }
    }
}

/// Where an element stands, for telling elements of a part apart.
pub(super) fn start(elem: &Elem) -> usize {
    elem.place().map_or(usize::MAX, |span: Span| span.start)
}
