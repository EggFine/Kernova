//! Writing tracked changes: around the runs that were put in or taken out,
//! and in the settings of what was formatted anew.

use super::comments::dates;
use super::{NAMESPACES, ParagraphExtras, write_paragraph_props, write_run_props};
use crate::vocab::{NS_MC, NS_W16DU};
use crate::xml::Writer;
use kernova_document::{
    BlockId, Document, MoveId, Paragraph, RunProps, Stamp, TableRow, TrackedEdit,
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};

/// The tracked changes of a document, which are numbered over all parts of
/// the package.
#[derive(Default)]
pub(crate) struct Tracked {
    is_any: bool,
    last: Cell<usize>,
    /// The ranges of moved text that begin and that end at a place, and the
    /// numbers they have.
    starts: HashMap<Place, Vec<MoveRange>>,
    ends: HashMap<Place, Vec<MoveRange>>,
}

/// A run of a paragraph, or, after its last one, the mark that ends it.
type Place = (BlockId, usize);

#[derive(Clone)]
struct MoveRange {
    number: usize,
    /// Whether the text was moved from there.
    is_from: bool,
    id: MoveId,
    by: Stamp,
}

impl MoveRange {
    fn name(&self, end: &str) -> String {
        let side = if self.is_from { "From" } else { "To" };
        format!("w:move{side}Range{end}")
    }
}

impl Tracked {
    pub fn new(doc: &Document) -> Self {
        let mut tracked = Tracked::default();
        // Text moved together is one range, from its first place to its last.
        let mut ranges: BTreeMap<(bool, MoveId), (Place, Place, Stamp)> = BTreeMap::new();
        for (block, paragraph) in doc.all_paragraphs() {
            if !paragraph.has_tracked() {
                continue;
            }
            tracked.is_any = true;
            let runs = paragraph.runs.iter();
            let edits = runs.map(|run| [run.props.deleted(), run.props.inserted()]);
            let mark = [paragraph.mark_deleted(), paragraph.mark_inserted()];
            for (at, [deleted, inserted]) in edits.chain([mark]).enumerate() {
                for (is_from, edit) in [(true, deleted), (false, inserted)] {
                    let Some((edit, id)) = edit.and_then(|edit| Some((edit, edit.moved?))) else {
                        continue;
                    };
                    let place = (block, at);
                    let range = ranges.entry((is_from, id));
                    let range = range.or_insert_with(|| (place, place, edit.by.clone()));
                    range.1 = place;
                }
            }
        }
        let mut rows = doc.tables().values().flat_map(|table| &table.rows);
        tracked.is_any |= rows.any(|row| !row.tracked.is_empty());
        for ((is_from, id), (first, last, by)) in ranges {
            let range = MoveRange {
                number: tracked.number(),
                is_from,
                id,
                by,
            };
            let starts = tracked.starts.entry(first).or_default();
            starts.push(range.clone());
            tracked.ends.entry(last).or_default().push(range);
        }
        tracked
    }

    fn number(&self) -> usize {
        self.last.set(self.last.get() + 1);
        self.last.get()
    }

    /// The namespaces of a part with paragraphs.
    pub fn namespaces(&self) -> Vec<(&'static str, &'static str)> {
        let mut all = NAMESPACES.to_vec();
        if self.is_any {
            all.extend([
                ("xmlns:mc", NS_MC),
                ("xmlns:w16du", NS_W16DU),
                ("mc:Ignorable", "w16du"),
            ]);
        }
        all
    }

    /// Calls `write` with the attributes that say who made a change.
    fn attributed<R>(
        &self,
        number: usize,
        by: &Stamp,
        write: impl FnOnce(&[(&str, &str)]) -> R,
    ) -> R {
        let (clock, universal) = dates(by.at);
        let number = number.to_string();
        let mut attrs = vec![("w:id", number.as_str()), ("w:author", by.author.name())];
        attrs.extend(clock.as_deref().map(|date| ("w:date", date)));
        attrs.extend(universal.as_deref().map(|date| ("w16du:dateUtc", date)));
        write(&attrs)
    }

    /// Begins an element that says who made a change.
    fn open(&self, w: &mut Writer, name: &str, by: &Stamp) {
        self.attributed(self.number(), by, |attrs| w.open(name, attrs));
    }

    pub fn write_starts(&self, w: &mut Writer, block: BlockId, run: usize) {
        for range in self.starts.get(&(block, run)).into_iter().flatten() {
            let name = format!("move{}", range.id.0);
            self.attributed(range.number, &range.by, |attrs| {
                let attrs = [attrs, &[("w:name", name.as_str())]].concat();
                w.empty(&range.name("Start"), &attrs);
            });
        }
    }

    pub fn write_ends(&self, w: &mut Writer, block: BlockId, run: usize) {
        for range in self.ends.get(&(block, run)).into_iter().flatten() {
            let number = range.number.to_string();
            w.empty(&range.name("End"), &[("w:id", &number)]);
        }
    }

    /// Writes that a row was put in or taken out, in its `w:trPr`.
    pub fn write_row(&self, w: &mut Writer, row: &TableRow) {
        for (name, edit) in edits(row.inserted(), row.deleted()) {
            self.open(w, name, &edit.by);
            w.close(name);
        }
    }

    /// Writes a run inside what says who put it in and took it out.
    pub fn around(&self, w: &mut Writer, props: &RunProps, write: impl FnOnce(&mut Writer)) {
        let edits = edits(props.inserted(), props.deleted());
        for (name, edit) in &edits {
            self.open(w, name, &edit.by);
        }
        write(w);
        for (name, _) in edits.iter().rev() {
            w.close(name);
        }
    }

    /// Writes how a run was formatted before, at the end of its `w:rPr`.
    pub fn write_was(&self, w: &mut Writer, props: &RunProps) {
        let was = props.formatted();
        let Some(was) = was.filter(|was| was.props != props.formatting()) else {
            return;
        };
        self.open(w, "w:rPrChange", &was.by);
        let mut inner = Writer::fragment();
        write_run_props(&mut inner, &was.props, true, None);
        match inner.is_empty() {
            true => w.empty("w:rPr", &[]),
            false => w.raw(inner),
        }
        w.close("w:rPrChange");
    }

    /// What a paragraph's `w:pPr` says of the mark that ends it, and of how
    /// it was formatted before.
    pub fn paragraph(
        &self,
        paragraph: &Paragraph,
        list_id: impl Fn(kernova_document::ListRef) -> Option<(usize, u8)>,
    ) -> (Option<Writer>, Option<Writer>) {
        let edits = edits(paragraph.mark_inserted(), paragraph.mark_deleted());
        let mark = (!edits.is_empty()).then(|| {
            let mut w = Writer::fragment();
            w.open("w:rPr", &[]);
            for (name, edit) in edits {
                self.attributed(self.number(), &edit.by, |attrs| w.empty(name, attrs));
            }
            w.close("w:rPr");
            w
        });
        let was = paragraph.formatted().map(|was| {
            let mut w = Writer::fragment();
            self.open(&mut w, "w:pPrChange", &was.by);
            let format = &was.format;
            let extras = ParagraphExtras {
                style: super::written_style(&format.style),
                list: format.list.and_then(list_id),
                ..Default::default()
            };
            let mut inner = Writer::fragment();
            write_paragraph_props(&mut inner, &format.props, extras);
            match inner.is_empty() {
                true => w.empty("w:pPr", &[]),
                false => w.raw(inner),
            }
            w.close("w:pPrChange");
            w
        });
        (mark, was)
    }
}

/// The elements that say who put something in and who took it out, from the
/// outermost.
fn edits<'a>(
    inserted: Option<&'a TrackedEdit>,
    deleted: Option<&'a TrackedEdit>,
) -> Vec<(&'static str, &'a TrackedEdit)> {
    let is_moved = |edit: &TrackedEdit| edit.moved.is_some();
    let inserted = inserted.map(|edit| (["w:ins", "w:moveTo"][usize::from(is_moved(edit))], edit));
    let deleted = deleted.map(|edit| (["w:del", "w:moveFrom"][usize::from(is_moved(edit))], edit));
    inserted.into_iter().chain(deleted).collect()
}
