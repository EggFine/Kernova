//! The elements of tracked changes around text.
//!
//! Each letter knows who put it in and who took it out, in the file and as
//! it is now. Where the two agree it stays in the elements it is in. Where
//! they do not, as after a change was accepted, those go from around it, and
//! new ones say what holds now. Something that shows nothing goes by the
//! letters around it: the parts of a field by what is in the field.

use super::{At, Place, Weaver, Wrap};
use crate::export::is_cut;
use crate::patch::atoms::{Atom, Part, Source};
use crate::patch::marks::AtomAt;
use kernova_document::{RunProps, TrackedEdit};
use kernova_ooxml::tree::{Elem, Item, Scope};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// What a tracked change did to what it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    In,
    Out,
}

const BOTH: [Side; 2] = [Side::In, Side::Out];

/// Who put something in, and who took it out.
pub(super) type Edits = [Option<Rc<TrackedEdit>>; 2];

/// What has been decided of that for something that is no letter.
pub(super) type Decided = [Option<Option<Rc<TrackedEdit>>>; 2];

/// Who put text in, and who took it out.
pub(super) fn edits(props: &RunProps) -> [Option<&TrackedEdit>; 2] {
    [props.inserted(), props.deleted()]
}

/// What the change did that an element says of what is in it.
pub(super) fn side_of(name: &str) -> Option<Side> {
    match name {
        "w:ins" | "w:moveTo" => Some(Side::In),
        "w:del" | "w:moveFrom" => Some(Side::Out),
        _ => None,
    }
}

/// The prefixes there are in a part once it says of changes when they were
/// made as newer versions of Word do.
pub(super) fn scope_of_changes(root: &Elem) -> Arc<Scope> {
    let mut root = root.clone();
    root.let_ignore("w16du");
    root.scope().clone()
}

/// The letters in one of the elements around atoms.
fn letters_in(source: &Source<'_>, place: usize) -> Range<usize> {
    let (_, atoms) = &source.around[&place];
    let mut found: Option<Range<usize>> = None;
    for atom in &source.atoms[atoms.clone()] {
        if let Part::Text(letters) | Part::Whole(letters) = &atom.part {
            let from = found.map_or(letters.start, |found| found.start);
            found = Some(from..letters.end);
        }
    }
    found.unwrap_or(0..0)
}

/// Gives text and the instructions of fields the names they have in what was
/// taken out, or those they have elsewhere.
pub(super) fn reword(elem: &mut Elem, is_cut: bool) {
    const NAMES: [[&str; 2]; 2] = [["w:t", "w:delText"], ["w:instrText", "w:delInstrText"]];
    // These have texts of their own in them.
    let is_other = |elem: &Elem| {
        matches!(
            elem.name(),
            "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent"
        )
    };
    fn is_wrong(elem: &Elem, is_cut: bool) -> bool {
        NAMES
            .iter()
            .any(|names| elem.is(names[usize::from(!is_cut)]))
    }
    if is_other(elem) || !elem.any(&|inner| is_wrong(inner, true) || is_wrong(inner, false)) {
        return;
    }
    if is_wrong(elem, is_cut) {
        let names = NAMES.iter().find(|names| names.contains(&elem.name()));
        if let Some(names) = names {
            elem.rename(names[usize::from(is_cut)]);
        }
    }
    let is_cut = is_cut || elem.is("w:del");
    for inner in elem.elements_mut() {
        reword(inner, is_cut);
    }
}

impl<'w> Weaver<'w, '_> {
    /// Who did one thing to a letter of the file, by what that says and as it
    /// is now; `None` for one that is gone.
    fn change_at(&self, at: At, side: Side) -> Option<[Option<&'w TrackedEdit>; 2]> {
        let (n, i) = super::Letters::now_at(self, at)?;
        let source = self.sources[at.0].as_ref()?;
        let was = match at.1 < source.letters.len() {
            true => edits(source.props(at.1)),
            false => {
                let paragraph = &self.text.paragraphs[at.0].paragraph;
                [paragraph.mark_inserted(), paragraph.mark_deleted()]
            }
        };
        let letters = self.letters.get(&n);
        let now = match letters.map(|letters| letters.get(i)) {
            // It is in a paragraph that is as it was.
            None => was,
            Some(Some((_, props))) => edits(props),
            Some(None) => {
                let paragraph = self.now[n].1;
                [paragraph.mark_inserted(), paragraph.mark_deleted()]
            }
        };
        Some([was[side as usize], now[side as usize]])
    }

    /// Decides on the marks of fields, by the letters in each.
    pub(super) fn edit_marks(&mut self, fields: Vec<(Vec<AtomAt>, Vec<At>)>) {
        for (atoms, letters) in fields {
            let mut decided = Decided::default();
            for side in BOTH {
                let changes = letters.iter().filter_map(|at| self.change_at(*at, side));
                let changes: Vec<_> = changes.collect();
                if changes.iter().all(|[was, now]| was == now) {
                    continue;
                }
                let all = changes.iter().all(|[_, now]| now.is_some());
                let first = changes.first().and_then(|[_, now]| *now);
                let edit = first.filter(|_| all).cloned();
                decided[side as usize] = Some(edit.map(Rc::new));
            }
            if decided.iter().any(Option::is_some) {
                for atom in atoms {
                    self.on_marks.insert(atom, decided.clone());
                }
            }
        }
    }

    /// Finds the elements of changes that hold others, such as a content
    /// control, and were accepted or rejected in part: they would cut those
    /// in two.
    pub(super) fn loosen(&mut self, places: &[Place]) {
        for &b in places {
            let source = self.source(b);
            for (place, (elem, atoms)) in &source.around {
                let Some(side) = side_of(elem.name()) else {
                    continue;
                };
                let holds_others = source.atoms[atoms.clone()].iter().any(|atom| {
                    let inside = atom.chain.iter().skip_while(|own| *own != place).skip(1);
                    let mut names = inside.map(|own| source.around[own].0.name());
                    names.any(|name| name != "w:r" && side_of(name).is_none())
                });
                if !holds_others {
                    continue;
                }
                let changes = letters_in(&source, *place)
                    .filter_map(|letter| self.change_at((b, letter), side));
                let is_same: Vec<bool> = changes.map(|[was, now]| was == now).collect();
                if is_same.contains(&true) && is_same.contains(&false) {
                    self.loose.insert((b, *place));
                }
            }
        }
    }

    /// Whether something that is no mark goes because all the letters are
    /// gone that one change put in or took out along with it.
    pub(super) fn goes_with_change(&self, b: Place, atom: &Atom<'_>) -> bool {
        let Some(source) = self.sources[b].as_ref() else {
            return false;
        };
        atom.chain.iter().any(|place| {
            let letters = letters_in(source, *place);
            side_of(source.around[place].0.name()).is_some()
                && !letters.is_empty()
                && letters.into_iter().all(|letter| {
                    let at = (b, letter);
                    !super::Letters::is_kept(self, at)
                })
        })
    }

    /// Who did what an element of the file says, as it is now with the
    /// letters around an atom in it: `None` if nothing changed about it.
    fn change_around(&self, b: Place, atom: &Atom<'_>, place: usize) -> Option<Now<'w>> {
        let source = self.sources[b].as_ref()?;
        let (elem, _) = &source.around[&place];
        let side = side_of(elem.name())?;
        let own = letters_in(source, place);
        let is_empty = own.is_empty();
        // One without letters goes with a neighbour that says the same.
        let letters = match is_empty {
            true => {
                let is_like = |letter: &usize| {
                    let around = source.atom_of.get(*letter).map(|atom| &source.atoms[*atom]);
                    around.is_some_and(|atom| {
                        atom.chain.iter().any(|place| {
                            let other = source.around[place].0;
                            let says = |elem: &Elem, name: &str| elem.attr(name).map(str::to_owned);
                            other.is(elem.name())
                                && ["w:author", "w:date"]
                                    .iter()
                                    .all(|name| says(other, name) == says(elem, name))
                        })
                    })
                };
                let near = atom.at.saturating_sub(1)..(atom.at + 1).min(source.letters.len());
                let near: Vec<usize> = near.filter(is_like).collect();
                near
            }
            false => {
                let before = (own.start..atom.at.min(own.end)).rev();
                before.chain(atom.at.max(own.start)..own.end).collect()
            }
        };
        let mut changes = letters
            .iter()
            .filter_map(|letter| self.change_at((b, *letter), side));
        match changes.next() {
            Some([was, now]) if was == now => Some(Now::Same(now)),
            Some([_, now]) => Some(Now::Other(now)),
            None if is_empty => Some(Now::Same(None)),
            None => Some(Now::Other(None)),
        }
    }

    /// What goes around something that is no letter.
    pub(super) fn chain_of_mark(&mut self, b: Place, index: usize) -> Vec<Wrap> {
        let source = self.source(b);
        let atom = &source.atoms[index];
        let decided = self.on_marks.get(&(b, index)).cloned().unwrap_or_default();
        let mut chain = Vec::with_capacity(atom.chain.len());
        let mut new = Edits::default();
        let mut is_known = [false; 2];
        for &place in &atom.chain {
            let own = Wrap::Own(b, place);
            let Some(side) = side_of(source.around[&place].0.name()) else {
                chain.push(own);
                continue;
            };
            let at = side as usize;
            is_known[at] = true;
            let is_loose = self.loose.contains(&(b, place));
            let edit = |edit: Option<&TrackedEdit>| edit.cloned().map(Rc::new);
            match (&decided[at], self.change_around(b, atom, place)) {
                (Some(decided), _) => new[at] = decided.clone(),
                (None, Some(Now::Same(now))) if is_loose && now.is_some() => new[at] = edit(now),
                (None, Some(Now::Other(now))) => new[at] = edit(now),
                (None, _) => chain.push(own),
            }
        }
        for side in BOTH {
            let at = side as usize;
            if is_known[at] {
                continue;
            }
            new[at] = match &decided[at] {
                Some(decided) => decided.clone(),
                None => self.goes_along(b, atom.at, side),
            };
        }
        self.put_edits(&mut chain, new);
        chain
    }

    /// The change that both letters around a place are newly in.
    fn goes_along(&self, b: Place, at: usize, side: Side) -> Option<Rc<TrackedEdit>> {
        let new = |letter: usize| match self.change_at((b, letter), side) {
            Some([None, Some(edit)]) => Some(edit),
            _ => None,
        };
        let (before, after) = (new(at.checked_sub(1)?)?, new(at)?);
        (before == after).then(|| Rc::new(before.clone()))
    }

    /// Puts the elements of changes around the run at the end of a chain, or
    /// around all if there is none: what was put in around what was taken
    /// out.
    pub(super) fn put_edits(&self, chain: &mut Vec<Wrap>, new: Edits) {
        let run = chain.iter().position(|wrap| self.is_run(wrap));
        let end = run.unwrap_or(chain.len());
        let [put_in, taken_out] = new;
        if let Some(edit) = taken_out {
            chain.insert(end, Wrap::Edit(Side::Out, edit));
        }
        if let Some(edit) = put_in {
            let is_out = |wrap: &Wrap| self.side(wrap) == Some(Side::Out);
            let others = chain[..end].iter().rev().take_while(|wrap| is_out(wrap));
            let place = end - others.count();
            chain.insert(place, Wrap::Edit(Side::In, edit));
        }
    }

    fn name(&self, wrap: &Wrap) -> Option<&str> {
        match wrap {
            Wrap::Own(b, place) => {
                let source = self.sources[*b].as_ref()?;
                Some(source.around.get(place)?.0.name())
            }
            Wrap::Run(..) => Some("w:r"),
            Wrap::Link(_) => Some("w:hyperlink"),
            Wrap::Edit(..) => None,
        }
    }

    pub(super) fn is_run(&self, wrap: &Wrap) -> bool {
        self.name(wrap) == Some("w:r")
    }

    pub(super) fn side(&self, wrap: &Wrap) -> Option<Side> {
        match wrap {
            Wrap::Edit(side, _) => Some(*side),
            wrap => side_of(self.name(wrap)?),
        }
    }

    /// Gives something the names that go with what is around it now.
    pub(super) fn reword_in(&self, chain: &[Wrap], item: &mut Item) {
        let is_cut = chain.iter().any(|wrap| match wrap {
            Wrap::Edit(side, edit) => *side == Side::Out && edit.moved.is_none(),
            wrap => self.name(wrap) == Some("w:del"),
        });
        if let Item::Elem(elem) = item {
            reword(elem, is_cut);
        }
    }

    /// Whether a field in one element has to be written in runs, for in them
    /// it can be said that it was taken out.
    pub(super) fn is_field_cut(item: &Item, was: &RunProps, now: &RunProps) -> bool {
        item.is("w:fldSimple") && is_cut(was) != is_cut(now)
    }
}

/// What is said now of something that a change is on.
enum Now<'w> {
    Same(Option<&'w TrackedEdit>),
    Other(Option<&'w TrackedEdit>),
}
