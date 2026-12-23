//! Reading tracked changes: who put something in or took it out, and what it
//! was formatted like before.

use super::Warning;
use super::body::BodyReader;
use super::comments::stamp;
use super::props::{RawParagraph, RawRun};
use crate::xml::Element;
use kernova_document::{
    MoveId, Paragraph, ParagraphFormat, ParagraphWas, Rare, RunProps, TextWas, TrackedEdit,
    TrackedParagraph,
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
            self.open
                .retain(|(from, open, _)| *from != is_from || open != id);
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
            self.warnings.add(Warning::TrackedChanges);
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
        read(self);
        *slot(&mut self.tracking, edit) = around;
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
            self.warnings.add(Warning::TrackedChanges);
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
                None => {}
            }
        }
        if let Some(change) = ppr.and_then(|ppr| ppr.child("w:pPrChange")) {
            let raw = change.child("w:pPr").map(RawParagraph::parse);
            let format = self.paragraph_format(&raw.unwrap_or_default());
            if format != ParagraphFormat::of(paragraph) {
                tracked.was = Some(Box::new(ParagraphWas {
                    by: stamp(change),
                    format,
                }));
            } else {
                self.warnings.add(Warning::TrackedChanges);
            }
        }
        if ppr.is_some_and(|ppr| {
            let section = ppr.child("w:sectPr");
            section.is_some_and(|section| section.child("w:sectPrChange").is_some())
        }) {
            self.warnings.add(Warning::TrackedChanges);
        }
        if tracked == TrackedParagraph::default() {
            return;
        }
        if !self.tracks {
            self.warnings.add(Warning::TrackedChanges);
            return;
        }
        paragraph.tracked = Rare::new(tracked);
    }

    /// Notes the tracked changes to a table itself, which the document has
    /// no place for: to its rows, cells and settings.
    pub(super) fn table_tracked(&mut self, table: &Element) {
        fn has_changes(element: &Element) -> bool {
            element.elements().any(|child| match child.name.as_str() {
                "w:tblPr" | "w:tblGrid" | "w:trPr" | "w:tcPr" | "w:tblPrEx" => {
                    child.elements().any(|setting| {
                        let name = setting.name.as_str();
                        name.ends_with("Change")
                            || matches!(
                                name,
                                "w:ins" | "w:del" | "w:cellIns" | "w:cellDel" | "w:cellMerge"
                            )
                    })
                }
                "w:tr" | "w:tc" | "w:sdt" | "w:sdtContent" | "w:customXml" => has_changes(child),
                _ => false,
            })
        }
        if has_changes(table) {
            self.warnings.add(Warning::TrackedChanges);
        }
    }
}
