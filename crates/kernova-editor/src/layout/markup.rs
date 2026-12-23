//! How tracked changes show, and the colours that say whose they are.

use gpui_kit::{Hsla, rgb};
use kernova_document::{
    Author, Block, Document, LineId, MoveId, Paragraph, Stamp, TableDef, TableId, TableRow,
    TrackedChange, TrackedEdit, View,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// How the tracked changes of a text show, as Word names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Markup {
    /// All of it: what was put in is underlined and what was taken out
    /// struck through, in the colour of who did it, with a line beside what
    /// changed.
    #[default]
    All,
    /// The text as it is with the changes, and a line beside them.
    Simple,
    /// The text as it is with the changes.
    None,
    /// The text as it was before them.
    Original,
}

impl Markup {
    pub const ALL: [Markup; 4] = [Markup::All, Markup::Simple, Markup::None, Markup::Original];

    /// What it leaves text out for, if it does.
    pub(crate) fn view(self) -> Option<View> {
        match self {
            Markup::All => None,
            Markup::Simple | Markup::None => Some(View::Final),
            Markup::Original => Some(View::Original),
        }
    }

    /// Whether a line stands beside what changed.
    pub fn shows_bars(self) -> bool {
        matches!(self, Markup::All | Markup::Simple)
    }
}

/// How a text is to look apart from what it says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub markup: Markup,
    pub authors: AuthorColors,
    pub moves: Moves,
}

impl Look {
    /// Everyone in a document in a colour of their own.
    pub fn of(doc: &Document, markup: Markup) -> Self {
        Look {
            markup,
            authors: AuthorColors::of(doc, 0),
            moves: Moves::of(&doc.tracked_changes()),
        }
    }

    /// Whether what was put in or taken out was moved.
    pub(crate) fn is_moved(&self, edit: &TrackedEdit) -> bool {
        edit.moved.is_some_and(|id| self.moves.0.contains(&id))
    }

    /// The colour of what was put in or taken out: that of who did it, or if
    /// it was moved, one that says so.
    pub(crate) fn color_of(&self, edit: &TrackedEdit) -> Hsla {
        match self.is_moved(edit) {
            true => rgb(MOVED_COLOR).into(),
            false => self.authors.color(&edit.by.author),
        }
    }
}

/// What was moved, of which both ends are there. If one is gone, the other
/// is text that was put in or taken out as any other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves(Rc<BTreeSet<MoveId>>);

impl Moves {
    pub fn of(changes: &[TrackedChange]) -> Self {
        Moves(Rc::new(
            changes.iter().filter_map(|change| change.moved).collect(),
        ))
    }

    /// Whether a block has text of something that is in only one of the two.
    pub(super) fn tell_apart(&self, other: &Moves, block: &Block) -> bool {
        let Some(paragraph) = block.as_paragraph().filter(|_| self != other) else {
            return false;
        };
        let mut moved = edits_of(paragraph).filter_map(|edit| edit.moved);
        moved.any(|id| self.0.contains(&id) != other.0.contains(&id))
    }
}

/// The green of what was moved, as in Word.
const MOVED_COLOR: u32 = 0x007A33;

/// What is behind the rows of a table that were put in, and behind those
/// that were taken out: the light blue and pink of Word. Text in the
/// colours of the authors can be read on both.
const INSERTED_ROW: u32 = 0xE3F0FC;
const DELETED_ROW: u32 = 0xFCE8EC;

/// What is behind a row of a table, if it was put in or taken out.
pub(super) fn row_tint(row: &TableRow) -> Option<Hsla> {
    match (row.deleted(), row.inserted()) {
        (Some(_), _) => Some(rgb(DELETED_ROW).into()),
        (None, Some(_)) => Some(rgb(INSERTED_ROW).into()),
        (None, None) => None,
    }
}

/// The colour of each author's comments and changes, in the order they
/// come. On white each has a contrast of at least 4.5 to 1, and two that
/// follow each other can be told apart without seeing red and green.
pub(crate) const AUTHOR_COLORS: [u32; 8] = [
    0x2B7364, 0x4D2489, 0xB93131, 0x14527B, 0x603010, 0x951863, 0x71601E, 0x9E31B9,
];

/// One of the authors' colours: on the paper, and where a card says who it
/// was.
pub fn author_color(index: usize) -> Hsla {
    rgb(AUTHOR_COLORS[index % AUTHOR_COLORS.len()]).into()
}

/// Who commented on a document or changed it, each with a colour. Whoever
/// comes later gets the next one, so that nobody's changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuthorColors {
    known: Rc<Vec<Author>>,
    /// Which of the colours the first one gets.
    first: usize,
}

impl AuthorColors {
    /// Everyone in a document: who wrote the comments in the order they
    /// came, and then who made the changes in the order of the text.
    pub fn of(doc: &Document, first: usize) -> Self {
        let mut colors = AuthorColors {
            first,
            ..AuthorColors::default()
        };
        for comment in doc.comments().values() {
            colors.meet(&comment.by.author);
        }
        for (_, paragraph) in doc.all_paragraphs() {
            colors.meet_all(paragraph);
        }
        for table in doc.tables().values() {
            colors.meet_rows(table);
        }
        colors
    }

    /// Gives the first one another colour, and with it everyone.
    pub(crate) fn start_with(&mut self, first: usize) {
        self.first = first;
    }

    /// Forgets everyone, for another document.
    pub(crate) fn forget(&mut self) {
        self.known = Rc::default();
    }

    /// Takes in someone new.
    pub(crate) fn meet(&mut self, author: &Author) {
        if !self.known.contains(author) {
            Rc::make_mut(&mut self.known).push(author.clone());
        }
    }

    /// Takes in whoever made the changes of a paragraph.
    pub(crate) fn meet_all(&mut self, paragraph: &Paragraph) {
        for by in made_by(paragraph) {
            self.meet(&by.author);
        }
    }

    /// Takes in whoever put in rows of a table or took them out.
    pub(crate) fn meet_rows(&mut self, table: &TableDef) {
        let edits = table
            .rows
            .iter()
            .flat_map(|row| [row.inserted(), row.deleted()]);
        for edit in edits.flatten() {
            self.meet(&edit.by.author);
        }
    }

    /// The colour of an author. Someone who has written nothing has the one
    /// they would get.
    pub fn color(&self, author: &Author) -> Hsla {
        let known = self.known.iter().position(|known| known == author);
        author_color(self.first + known.unwrap_or(self.known.len()))
    }

    /// Whether everyone in `self` has the same colour in `other`.
    pub(super) fn is_within(&self, other: &AuthorColors) -> bool {
        self.first == other.first && other.known.starts_with(&self.known)
    }
}

/// What was put in or taken out of a paragraph: its text and the mark that
/// ends it.
fn edits_of(paragraph: &Paragraph) -> impl Iterator<Item = &TrackedEdit> {
    let marks = [paragraph.mark_inserted(), paragraph.mark_deleted()];
    let runs = paragraph.runs.iter();
    let runs = runs.flat_map(|run| [run.props.inserted(), run.props.deleted()]);
    runs.chain(marks).flatten()
}

/// Who made the tracked changes of a paragraph.
fn made_by(paragraph: &Paragraph) -> impl Iterator<Item = &Stamp> {
    let edits = edits_of(paragraph).map(|edit| &edit.by);
    let runs = paragraph.runs.iter();
    let formatted = runs.filter_map(|run| Some(&run.props.formatted()?.by));
    let of_paragraph = paragraph.formatted().map(|was| &was.by);
    edits.chain(formatted).chain(of_paragraph)
}

/// Whether a block has tracked changes of its own.
pub(super) fn is_tracked(block: &Block) -> bool {
    block.as_paragraph().is_some_and(Paragraph::has_tracked)
}

/// The rows of the tables of a document that were put in or taken out, seen
/// to for a table once something asks for it.
pub(super) struct TrackedRows<'a> {
    doc: &'a Document,
    known: RefCell<HashMap<TableId, Rc<HashMap<LineId, &'a TableRow>>>>,
}

impl<'a> TrackedRows<'a> {
    pub fn new(doc: &'a Document) -> Self {
        TrackedRows {
            doc,
            known: RefCell::default(),
        }
    }

    pub fn table(&self, id: TableId) -> Option<&'a TableDef> {
        self.doc.table(id)
    }

    fn of(&self, id: TableId) -> Rc<HashMap<LineId, &'a TableRow>> {
        let mut known = self.known.borrow_mut();
        let rows = known.entry(id).or_insert_with(|| {
            let rows = self.table(id).into_iter().flat_map(|table| &table.rows);
            let tracked = rows.filter(|row| !row.tracked.is_empty());
            Rc::new(tracked.map(|row| (row.id, row)).collect())
        });
        rows.clone()
    }

    /// The tables with any.
    pub fn tables(&self) -> impl Iterator<Item = TableId> {
        let all = self.doc.tables().keys().copied();
        all.filter(|id| self.has_any(*id))
    }

    /// Whether any row of a table is one.
    pub fn has_any(&self, id: TableId) -> bool {
        !self.of(id).is_empty()
    }

    /// The row a block is in, if it is one.
    pub fn row(&self, block: &Block) -> Option<&'a TableRow> {
        let cell = block.as_paragraph()?.cell?;
        self.of(cell.table).get(&cell.row).copied()
    }

    /// Whether a view does not show all of a table.
    pub fn leaves_out(&self, id: TableId, view: View) -> bool {
        self.of(id).values().any(|row| !row.is_shown(view))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How light a part of a colour is, from how it is written.
    fn linear(part: f64) -> f64 {
        match part <= 0.04045 {
            true => part / 12.92,
            false => ((part + 0.055) / 1.055).powf(2.4),
        }
    }

    fn parts(color: u32) -> [f64; 3] {
        [16, 8, 0].map(|shift| linear(f64::from(color >> shift & 0xFF) / 255.))
    }

    /// As someone sees a colour who does not see `red` or else green: the
    /// matrices of Machado, Oliveira and Fernandes (2009).
    fn seen_without(red: bool, color: [f64; 3]) -> [f64; 3] {
        let matrix = match red {
            true => [
                [0.152286, 1.052583, -0.204868],
                [0.114503, 0.786281, 0.099216],
                [-0.003882, -0.048116, 1.051998],
            ],
            false => [
                [0.367322, 0.860646, -0.227968],
                [0.280085, 0.672501, 0.047413],
                [-0.011820, 0.042940, 0.968881],
            ],
        };
        matrix.map(|row| {
            let mixed: f64 = row.iter().zip(color).map(|(of, part)| of * part).sum();
            mixed.clamp(0., 1.)
        })
    }

    /// A colour's place in CIE Lab, where distances are as seen.
    fn lab([r, g, b]: [f64; 3]) -> [f64; 3] {
        let f = |t: f64| match t > 0.008856 {
            true => t.cbrt(),
            false => 7.787 * t + 16. / 116.,
        };
        let x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
        let y = f(0.2126729 * r + 0.7151522 * g + 0.0721750 * b);
        let z = f((0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883);
        [116. * y - 16., 500. * (x - y), 200. * (y - z)]
    }

    fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (a, b) = (lab(a), lab(b));
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    #[test]
    fn authors_colors_can_be_read_on_paper_and_in_tracked_rows() {
        let light = |color| {
            let [r, g, b] = parts(color);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        for color in AUTHOR_COLORS.into_iter().chain([MOVED_COLOR]) {
            for behind in [0xFFFFFF, INSERTED_ROW, DELETED_ROW] {
                let contrast = (light(behind) + 0.05) / (light(color) + 0.05);
                let on = format!("{color:06X} on {behind:06X}");
                assert!(contrast >= 4.5, "{on}: {contrast:.2}");
            }
        }
    }

    #[test]
    fn two_authors_in_a_row_can_be_told_apart_without_seeing_red_or_green() {
        let count = AUTHOR_COLORS.len();
        for at in 0..count {
            let pair = [at, (at + 1) % count].map(|at| parts(AUTHOR_COLORS[at]));
            let distances = [
                apart(pair[0], pair[1]),
                apart(seen_without(true, pair[0]), seen_without(true, pair[1])),
                apart(seen_without(false, pair[0]), seen_without(false, pair[1])),
            ];
            // 2.3 is the least anyone sees.
            assert!(
                distances.iter().all(|far| *far > 20.),
                "{at}: {distances:?}"
            );
        }
    }
}
