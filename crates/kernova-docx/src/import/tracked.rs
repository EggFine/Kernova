//! Reading tracked changes: who put something in or took it out, and what it
//! was formatted like before.

use super::Kept;
use super::body::{BodyReader, table_rows};
use super::comments::stamp;
use super::props::{RawParagraph, RawRun};
use crate::vocab::is_change;
use crate::xml::Element;
use kernova_document::{
    MoveId, Paragraph, ParagraphFormat, ParagraphWas, Rare, RunProps, TextWas, TrackedEdit,
    TrackedParagraph, TrackedRow,
};
use std::collections::HashMap;

/// What the elements around the text being read say of it.
#[derive(Default)]
pub(super) struct Tracking {
    inserted: Option<Box<TrackedEdit>>,
    deleted: Option<Box<TrackedEdit>>,
    /// The moves read so far, by name.
    moves: HashMap<String, MoveId>,
    /// The ranges of moves that began and did not end yet: whether text was
    /// moved from there, and the id that names the end.
    open: Vec<(bool, String, MoveId)>,
    /// The last one of each side that ended in the paragraph being read.
    ended: [Option<MoveId>; 2],
}

/// What an element that holds changed text says of it.
#[derive(Clone, Copy, PartialEq)]
enum Edit {
    In,
    Out,
}

fn edit_of(element: &Element) -> Option<Edit> {
    match element.name.as_str() {
        "w:ins" | "w:moveTo" => Some(Edit::In),
        "w:del" | "w:moveFrom" => Some(Edit::Out),
        _ => None,
    }
}

/// Whether an element holds text that was put in or taken out.
pub(super) fn is_edit(element: &Element) -> bool {
    edit_of(element).is_some()
}

/// Whether an element marks where a range of moved text begins or ends.
pub(super) fn is_move_mark(element: &Element) -> bool {
    matches!(
        element.name.as_str(),
        "w:moveFromRangeStart" | "w:moveFromRangeEnd" | "w:moveToRangeStart" | "w:moveToRangeEnd"
    )
}

impl Tracking {
    fn edit(&self, element: &Element) -> Box<TrackedEdit> {
        let is_from = element.is("w:moveFrom");
        let is_move = is_from || element.is("w:moveTo");
        let open = self.open.iter().rev().filter(|_| is_move);
        let mut moved = open.filter(|(from, ..)| *from == is_from);
        Box::new(TrackedEdit {
            by: stamp(element),
            moved: moved.next().map(|(_, _, id)| *id),
        })
    }

    pub fn move_mark(&mut self, mark: &Element) {
        let is_from = mark.name.starts_with("w:moveFrom");
        let id = mark.attr("w:id").unwrap_or_default().trim();
        if mark.name.ends_with("End") {
            let is_it =
                |(from, open, _): &mut (bool, String, MoveId)| *from == is_from && open == id;
            if let Some((_, _, id)) = self.open.extract_if(.., is_it).last() {
                self.ended[usize::from(is_from)] = Some(id);
            }
            return;
        }
        let name = mark.attr("w:name").map(str::trim);
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            return;
        };
        let next = MoveId(self.moves.len() as u64 + 1);
        let moved = *self.moves.entry(name.to_owned()).or_insert(next);
        self.open.push((is_from, id.to_owned(), moved));
    }

    /// What the mark that ends the paragraph being read was moved with. It
    /// is said before the text, in which that may begin or end.
    fn mark_moved(&self, is_from: bool) -> Option<MoveId> {
        let mut open = self.open.iter().rev();
        let open = open.find(|(from, ..)| *from == is_from);
        open.map(|(_, _, id)| *id)
            .or(self.ended[usize::from(is_from)])
    }

    /// What there is to say of a text that is read in between, which knows
    /// the moves of the others.
    pub fn beside(&mut self) -> Tracking {
        Tracking {
            moves: std::mem::take(&mut self.moves),
            ..Tracking::default()
        }
    }

    /// Goes on after a text that was read in between.
    pub fn go_on(&mut self, around: Tracking) {
        let moves = std::mem::take(&mut self.moves);
        *self = Tracking { moves, ..around };
    }

    /// The names of the moves.
    pub fn names(&mut self) -> HashMap<MoveId, String> {
        let moves = std::mem::take(&mut self.moves).into_iter();
        moves.map(|(name, id)| (id, name)).collect()
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted.is_some()
    }

    /// Says of text that comes now who put it in or took it out.
    pub fn on_text(&self, props: &mut RunProps) {
        if self.inserted.is_none() && self.deleted.is_none() {
            return;
        }
        props.tracked.change(|tracked| {
            tracked.inserted = self.inserted.clone();
            tracked.deleted = self.deleted.clone();
        });
    }
}

impl BodyReader<'_, '_> {
    /// Reads what an element that holds changed text holds. Text that was
    /// taken out is there no more where changes are not tracked.
    pub(super) fn edited(&mut self, element: &Element, read: impl FnOnce(&mut Self)) {
        let Some(edit) = edit_of(element) else {
            return read(self);
        };
        if !self.tracks {
            self.warnings.keep(Kept::Revisions, 1);
            if edit == Edit::In {
                read(self);
            }
            return;
        }
        let by = Some(self.tracking.edit(element));
        fn slot(tracking: &mut Tracking, edit: Edit) -> &mut Option<Box<TrackedEdit>> {
            match edit {
                Edit::In => &mut tracking.inserted,
                Edit::Out => &mut tracking.deleted,
            }
        }
        let around = std::mem::replace(slot(&mut self.tracking, edit), by);
        let before = self.letters;
        read(self);
        *slot(&mut self.tracking, edit) = around;
        // One that is on nothing to be seen cannot be told.
        if self.letters == before && holds_more_than_marks(element) {
            self.warnings.keep(Kept::Revisions, 1);
        }
    }

    /// Says of a run's text how it was formatted before, as its `w:rPr`
    /// says.
    pub(super) fn was_formatted(&mut self, rpr: &Element, props: &mut RunProps) {
        let Some(change) = rpr.child("w:rPrChange") else {
            return;
        };
        let was = change.child("w:rPr").map(|rpr| self.run_props(rpr).0);
        let was = was.unwrap_or_default();
        if !self.tracks || was == props.formatting() {
            self.warnings.keep(Kept::Revisions, 1);
            return;
        }
        props.tracked.change(|tracked| {
            tracked.was = Some(Box::new(TextWas {
                by: stamp(change),
                props: was,
            }));
        });
    }

    /// The formatting a `w:rPr` gives, and whether it hides the text.
    pub(super) fn run_props(&self, rpr: &Element) -> (RunProps, bool) {
        let raw = RawRun::parse(rpr, &self.styles.theme);
        let mut props = raw.props;
        props.style = raw
            .style
            .as_deref()
            .and_then(|id| self.styles.character_style(id));
        (props, raw.hidden)
    }

    /// Says of a paragraph what its `w:pPr` says was done to it.
    pub(super) fn paragraph_tracked(&mut self, ppr: Option<&Element>, paragraph: &mut Paragraph) {
        let mut tracked = TrackedParagraph {
            inserted: self.tracking.inserted.clone(),
            deleted: self.tracking.deleted.clone(),
            was: None,
        };
        let mark = ppr.and_then(|ppr| ppr.child("w:rPr"));
        for element in mark.into_iter().flat_map(Element::elements) {
            match edit_of(element) {
                Some(Edit::In) => tracked.inserted = Some(self.tracking.edit(element)),
                Some(Edit::Out) => tracked.deleted = Some(self.tracking.edit(element)),
                // How the mark itself looks is not to be seen.
                None if element.is("w:rPrChange") => self.warnings.keep(Kept::Revisions, 1),
                None => {}
            }
        }
        if let Some(change) = ppr.and_then(|ppr| ppr.child("w:pPrChange")) {
            let raw = change.child("w:pPr").map(RawParagraph::parse);
            let (format, _) = self.paragraph_format(&raw.unwrap_or_default());
            if format != ParagraphFormat::of(paragraph) {
                tracked.was = Some(Box::new(ParagraphWas {
                    by: stamp(change),
                    format,
                }));
            } else {
                self.warnings.keep(Kept::Revisions, 1);
            }
        }
        self.tracking.ended = [None; 2];
        for name in ["w:numPr", "w:sectPr"] {
            let own = ppr.and_then(|ppr| ppr.child(name));
            let count = own.map_or(0, changes_in);
            self.warnings.keep(Kept::Revisions, count);
        }
        if tracked == TrackedParagraph::default() {
            return;
        }
        if !self.tracks {
            self.warnings.keep(Kept::Revisions, 1);
            return;
        }
        paragraph.tracked = Rare::new(tracked);
    }

    /// Says of the mark that ends a paragraph with what it was moved, now
    /// that the text before it was read.
    pub(super) fn paragraph_moved(&self, ppr: Option<&Element>, paragraph: &mut Paragraph) {
        let mark = ppr.and_then(|ppr| ppr.child("w:rPr"));
        for element in mark.into_iter().flat_map(Element::elements) {
            let is_from = element.is("w:moveFrom");
            if !is_from && !element.is("w:moveTo") || paragraph.tracked.is_empty() {
                continue;
            }
            let moved = self.tracking.mark_moved(is_from);
            paragraph.tracked.change(|tracked| {
                let side = match is_from {
                    true => &mut tracked.deleted,
                    false => &mut tracked.inserted,
                };
                if let Some(edit) = side {
                    edit.moved = moved;
                }
            });
        }
    }

    /// Whether a row was put in or taken out, as its `w:trPr` says.
    pub(super) fn row_tracked(&self, properties: Option<&Element>) -> TrackedRow {
        let mut tracked = TrackedRow::default();
        let own = properties.filter(|_| self.tracks);
        for element in own.into_iter().flat_map(Element::elements) {
            match edit_of(element) {
                Some(Edit::In) => tracked.inserted = Some(self.tracking.edit(element)),
                Some(Edit::Out) => tracked.deleted = Some(self.tracking.edit(element)),
                None => {}
            }
        }
        tracked
    }

    /// Notes the tracked changes to a table itself, which the document has
    /// no place for: to its cells and settings, and, `with_rows`, that rows
    /// were put in or taken out.
    pub(super) fn table_tracked(&mut self, table: &Element, with_rows: bool) {
        fn count(element: &Element) -> usize {
            let children = element.elements();
            let counts = children.map(|child| match child.name.as_str() {
                "w:tblPr" | "w:tblGrid" | "w:trPr" | "w:tcPr" | "w:tblPrEx" => changes_in(child),
                "w:tr" | "w:tc" | "w:sdt" | "w:sdtContent" | "w:customXml" => count(child),
                _ => 0,
            });
            counts.sum()
        }
        let rows = table_rows(table).filter_map(|row| row.child("w:trPr"));
        let rows = rows
            .flat_map(Element::elements)
            .filter(|elem| is_edit(elem));
        let read = if with_rows { 0 } else { rows.count() };
        self.warnings.keep(Kept::Revisions, count(table) - read);
    }
}

/// How many tracked changes there are in an element. Of alternatives only
/// one counts.
pub(super) fn changes_in(element: &Element) -> usize {
    let children = element.elements().filter(|child| !child.is("mc:Choice"));
    let counts = children.map(|child| usize::from(is_change(&child.name)) + changes_in(child));
    counts.sum()
}

/// Whether an element holds anything besides marks that go with the text
/// around them.
fn holds_more_than_marks(element: &Element) -> bool {
    element.elements().any(|child| match child.name.as_str() {
        "w:r" => holds_more_than_marks(child),
        "w:rPr" | "w:fldChar" | "w:instrText" | "w:delInstrText" => false,
        "w:proofErr" | "w:lastRenderedPageBreak" => false,
        name => !name.ends_with("Start") && !name.ends_with("End"),
    })
}
