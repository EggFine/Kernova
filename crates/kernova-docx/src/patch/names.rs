//! Which part of the file is which part of the document.
//!
//! Opening a file numbers its paragraphs, tables, lists and pictures
//! afresh, always alike. A document that was kept in one of Kernova's own
//! files has numbers of its own, which are stored beside the Office file in
//! groups, in the order in which the text names what they are of.

use crate::import::trace::Piece;
use kernova_document::{
    Block, BlockId, CellRef, CommentMarks, Document, ImageId, LineId, ListId, MoveId, PageEdge,
    PageKind, Paragraph, RunProps, SectionId, StoryId, StoryKind, TableDef, TableId, TrackedEdit,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};

/// Something with a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Name {
    Story(StoryId),
    Block(BlockId),
    Table(TableId),
    Row(TableId, LineId),
    Column(TableId, LineId),
    List(ListId),
    Image(ImageId),
    Section(SectionId),
    Move(MoveId),
}

/// The texts of a document in the order its sections show them: the body,
/// then headers and footers, then the others.
pub(super) fn texts(doc: &Document) -> Vec<StoryId> {
    let mut texts = vec![StoryId::BODY];
    let spans = doc.section_spans();
    let sections = spans.iter().filter_map(|span| doc.section(span.id));
    for section in sections {
        for edge in [PageEdge::Header, PageEdge::Footer] {
            for kind in [PageKind::Even, PageKind::Usual, PageKind::First] {
                texts.extend(section.stories(edge).get(kind));
            }
        }
    }
    texts.extend(doc.stories().map(|(id, _)| id));
    let mut seen = HashSet::new();
    texts.retain(|id| seen.insert(*id));
    texts
}

/// Names of one sort that a text of a document brings up, with a number for
/// the sort and the kind of the text.
struct Group {
    code: u64,
    names: Vec<Name>,
}

/// Everything the text of a document names, in the order it comes up.
///
/// The groups are for telling what is what even when a later version of
/// Kernova reads more from a file than the one that stored the numbers did.
fn named(doc: &Document) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut seen = HashSet::new();
    let kinds: HashMap<StoryId, StoryKind> = doc.stories().collect();
    for text in texts(doc) {
        let kind = match kinds.get(&text) {
            None => 0,
            Some(StoryKind::Header) => 1,
            Some(StoryKind::Footer) => 2,
            Some(StoryKind::Comment) => 3,
            Some(StoryKind::Footnote) => 4,
            Some(StoryKind::Endnote) => 5,
            Some(StoryKind::TextBox) => 6,
        };
        // The text itself, its blocks, tables, lists, pictures, sections.
        let mut sorts: [Vec<Name>; 6] = Default::default();
        let mut lines: Vec<Vec<Name>> = Vec::new();
        let mut add = |sort: usize, name: Name| {
            let is_new = seen.insert(name);
            if is_new {
                sorts[sort].push(name);
            }
            is_new
        };
        add(0, Name::Story(text));
        for block in doc.story(text).unwrap_or_default() {
            add(1, Name::Block(block.id));
            let Some(paragraph) = block.as_paragraph() else {
                continue;
            };
            if let Some(cell) = paragraph.cell
                && add(2, Name::Table(cell.table))
                && let Some(table) = doc.table(cell.table)
            {
                let rows = table.rows.iter().map(|row| Name::Row(cell.table, row.id));
                let columns = table.columns.iter();
                let columns = columns.map(|column| Name::Column(cell.table, column.id));
                lines.extend([rows.collect(), columns.collect()]);
            }
            if let Some(list) = paragraph.list {
                add(3, Name::List(list.list));
            }
            for (_, image) in paragraph.images() {
                add(4, Name::Image(image.image));
            }
            if let Some(section) = paragraph.section {
                add(5, Name::Section(section));
            }
        }
        let code = |sort: u64| kind * 8 + sort;
        let sorts = sorts.into_iter().zip(0..);
        groups.extend(sorts.map(|(names, sort)| Group {
            code: code(sort),
            names,
        }));
        groups.extend(
            lines
                .into_iter()
                .zip([6, 7].into_iter().cycle())
                .map(|(names, sort)| Group {
                    code: code(sort),
                    names,
                }),
        );
    }
    // What only tracked changes name, all over the document.
    let mut moves = Vec::new();
    let mut lists = Vec::new();
    for text in texts(doc) {
        for (_, paragraph) in paragraphs(doc.story(text).unwrap_or_default()) {
            if !paragraph.has_tracked() {
                continue;
            }
            for id in moves_in(paragraph) {
                if seen.insert(Name::Move(id)) {
                    moves.push(Name::Move(id));
                }
            }
            let list = paragraph.formatted().and_then(|was| was.format.list);
            if let Some(list) = list.map(|list| Name::List(list.list))
                && seen.insert(list)
            {
                lists.push(list);
            }
        }
    }
    groups.extend([(56, moves), (57, lists)].map(|(code, names)| Group { code, names }));
    groups.retain(|group| !group.names.is_empty());
    groups
}

/// The moves that a paragraph has an end of, in order.
fn moves_in(paragraph: &Paragraph) -> impl Iterator<Item = MoveId> + '_ {
    let runs = paragraph.runs.iter().map(|run| &run.props);
    let in_runs = runs.flat_map(|props| [props.deleted(), props.inserted()]);
    let edits = in_runs.chain([paragraph.mark_deleted(), paragraph.mark_inserted()]);
    edits.flatten().filter_map(|edit| edit.moved)
}

/// The number that a name has in its document.
fn own_number(name: Name) -> u64 {
    match name {
        // The body has no number of its own.
        Name::Story(id) => id.start().map_or(0, |block| block.0),
        Name::Block(id) => id.0,
        Name::Table(id) => id.0,
        Name::Row(_, id) | Name::Column(_, id) => id,
        Name::List(id) => id.0,
        Name::Image(id) => id.0,
        Name::Section(id) => id.0,
        Name::Move(id) => id.0,
    }
}

/// The numbers of what a document names, for storing beside the file that
/// it is read from: each group's code and length, and the numbers.
fn listed(doc: &Document, number: impl Fn(Name) -> u64) -> Vec<u64> {
    let mut numbers = Vec::new();
    for Group { code, names } in named(doc) {
        numbers.extend([code, names.len() as u64]);
        numbers.extend(names.into_iter().map(&number));
    }
    numbers
}

/// The numbers for a file that says just what the document it is read as
/// does.
pub(super) fn numbers(doc: &Document) -> Vec<u64> {
    listed(doc, own_number)
}

/// A paragraph with its number.
pub(super) type Numbered<'d> = (BlockId, &'d Paragraph);

/// The numbers for a file that was read back as `back` and is what `now`
/// was saved as, given the texts and the paragraphs that are the same in
/// both.
pub(super) fn numbers_in(
    back: &Document,
    now: &Document,
    texts: &[(StoryId, StoryId)],
    paragraphs: &[(Numbered<'_>, Numbered<'_>)],
) -> Vec<u64> {
    let mut known: HashMap<Name, u64> = HashMap::new();
    for (a, b) in texts {
        known.insert(Name::Story(*a), own_number(Name::Story(*b)));
    }
    for ((a, old), (b, new)) in paragraphs {
        known.insert(Name::Block(*a), b.0);
        if let (Some(a), Some(b)) = (old.cell, new.cell)
            && known.insert(Name::Table(a.table), b.table.0).is_none()
            && let (Some(old), Some(new)) = (back.table(a.table), now.table(b.table))
        {
            let rows = old.rows.iter().zip(&new.rows);
            known.extend(rows.map(|(old, new)| (Name::Row(a.table, old.id), new.id)));
            let columns = old.columns.iter().zip(&new.columns);
            known.extend(columns.map(|(old, new)| (Name::Column(a.table, old.id), new.id)));
        }
        if let (Some(a), Some(b)) = (old.list, new.list) {
            known.entry(Name::List(a.list)).or_insert(b.list.0);
        }
        for ((_, a), (_, b)) in old.images().zip(new.images()) {
            known.entry(Name::Image(a.image)).or_insert(b.image.0);
        }
        for (a, b) in moves_in(old).zip(moves_in(new)) {
            known.entry(Name::Move(a)).or_insert(b.0);
        }
        let was = |paragraph: &Paragraph| paragraph.formatted()?.format.list;
        if let (Some(a), Some(b)) = (was(old), was(new)) {
            known.entry(Name::List(a.list)).or_insert(b.list.0);
        }
        if let (Some(a), Some(b)) = (old.section, new.section) {
            known.insert(Name::Section(a), b.0);
        }
    }
    listed(back, |name| {
        let unknown = || UNKNOWN + own_number(name);
        known.get(&name).copied().unwrap_or_else(unknown)
    })
}

/// What the numbers stored with a file say of what it is read as now.
fn told(was: &Document, numbers: &[u64]) -> HashMap<Name, u64> {
    let mut stored: HashMap<u64, VecDeque<&[u64]>> = HashMap::new();
    let mut rest = numbers;
    while let [code, count, after @ ..] = rest {
        let Some((own, after)) = usize::try_from(*count)
            .ok()
            .and_then(|count| after.split_at_checked(count))
        else {
            break;
        };
        stored.entry(*code).or_default().push_back(own);
        rest = after;
    }
    let mut known = HashMap::new();
    for Group { code, names } in named(was) {
        let own = stored.get_mut(&code).and_then(VecDeque::pop_front);
        if let Some(own) = own.filter(|own| own.len() == names.len()) {
            known.extend(names.into_iter().zip(own.iter().copied()));
        }
    }
    known
}

/// Numbers from here on are of what the document has nothing for.
const UNKNOWN: u64 = 1 << 62;

/// Gives what a file holds the numbers it has in the document.
#[derive(Default)]
pub(super) struct Names {
    known: Option<HashMap<Name, u64>>,
    /// The stories that are in the document.
    there: HashSet<StoryId>,
}

impl Names {
    /// `was` is what the file was read as, `numbers` those stored with it,
    /// if there are any, and `now` the document.
    pub fn new(was: &Document, numbers: &[u64], now: &Document) -> Names {
        let known = (!numbers.is_empty()).then(|| told(was, numbers));
        let mut found = Names {
            known,
            there: now
                .stories()
                .map(|(id, _)| id)
                .chain([StoryId::BODY])
                .collect(),
        };
        // A picture whose number is not known, or not in the document any
        // more, is the one that looks the same. Those that stand for what
        // Kernova does not show look otherwise when they are drawn anew.
        if let Some(known) = &mut found.known {
            for (id, image) in was.images() {
                let name = Name::Image(*id);
                let here = known.get(&name).map(|here| ImageId(*here));
                let is_there = here.is_some_and(|here| now.image(here).is_some());
                if !is_there && let Some((here, _)) = now.images().iter().find(|(_, i)| *i == image)
                {
                    known.insert(name, here.0);
                }
            }
        }
        found
    }

    fn number(&self, name: Name, own: u64) -> u64 {
        match &self.known {
            None => own,
            Some(known) => known.get(&name).copied().unwrap_or(UNKNOWN + own),
        }
    }

    pub fn block(&self, id: BlockId) -> BlockId {
        BlockId(self.number(Name::Block(id), id.0))
    }

    pub fn table(&self, id: TableId) -> TableId {
        TableId(self.number(Name::Table(id), id.0))
    }

    pub fn row(&self, table: TableId, id: LineId) -> LineId {
        self.number(Name::Row(table, id), id)
    }

    pub fn column(&self, table: TableId, id: LineId) -> LineId {
        self.number(Name::Column(table, id), id)
    }

    pub fn list(&self, id: ListId) -> ListId {
        ListId(self.number(Name::List(id), id.0))
    }

    pub fn image(&self, id: ImageId) -> ImageId {
        ImageId(self.number(Name::Image(id), id.0))
    }

    pub fn section(&self, id: SectionId) -> SectionId {
        match id {
            SectionId::LAST => id,
            _ => SectionId(self.number(Name::Section(id), id.0)),
        }
    }

    /// The number of a text, whether or not it is still there.
    pub fn story_id(&self, id: StoryId) -> StoryId {
        match id.start() {
            Some(block) => StoryId::starting_at(BlockId(self.number(Name::Story(id), block.0))),
            None => id,
        }
    }

    /// The document's text for one of the file; `None` if it is gone.
    pub fn story(&self, id: StoryId) -> Option<StoryId> {
        Some(self.story_id(id)).filter(|id| self.there.contains(id))
    }

    fn comments(&self, marks: &mut CommentMarks) {
        if !marks.is_empty() {
            *marks = marks.iter().map(|id| self.story_id(id)).collect();
        }
    }

    pub fn moved(&self, id: MoveId) -> MoveId {
        MoveId(self.number(Name::Move(id), id.0))
    }

    fn moves(&self, props: &mut RunProps) {
        let is_moved = |edit: Option<&TrackedEdit>| edit.is_some_and(|edit| edit.moved.is_some());
        if is_moved(props.inserted()) || is_moved(props.deleted()) {
            props.tracked.change(|tracked| {
                for edit in [&mut tracked.inserted, &mut tracked.deleted] {
                    self.moved_edit(edit);
                }
            });
        }
    }

    fn moved_edit(&self, edit: &mut Option<Box<TrackedEdit>>) {
        if let Some(id) = edit.as_mut().and_then(|edit| edit.moved.as_mut()) {
            *id = self.moved(*id);
        }
    }

    pub fn paragraph(&self, paragraph: &Paragraph) -> Paragraph {
        let mut paragraph = paragraph.clone();
        if self.known.is_none() {
            return paragraph;
        }
        if let Some(list) = &mut paragraph.list {
            list.list = self.list(list.list);
        }
        if let Some(cell) = &mut paragraph.cell {
            let table = cell.table;
            *cell = CellRef {
                table: self.table(table),
                row: self.row(table, cell.row),
                column: self.column(table, cell.column),
            };
        }
        paragraph.section = paragraph.section.map(|section| self.section(section));
        self.comments(&mut paragraph.comments);
        if !paragraph.tracked.is_empty() {
            paragraph.tracked.change(|tracked| {
                for edit in [&mut tracked.inserted, &mut tracked.deleted] {
                    self.moved_edit(edit);
                }
                let list = tracked
                    .was
                    .as_mut()
                    .and_then(|was| was.format.list.as_mut());
                if let Some(list) = list {
                    list.list = self.list(list.list);
                }
            });
        }
        for run in &mut paragraph.runs {
            self.comments(&mut run.props.comments);
            self.moves(&mut run.props);
            if let Some(image) = &mut run.props.image {
                image.image = self.image(image.image);
            }
        }
        paragraph
    }

    /// The text of a paragraph with the document's numbers of its pictures
    /// and moves.
    pub fn pieces<'t>(&self, pieces: &'t [Piece]) -> Cow<'t, [Piece]> {
        let is_numbered =
            |piece: &Piece| piece.props.image.is_some() || !piece.props.tracked.is_empty();
        if self.known.is_none() || !pieces.iter().any(is_numbered) {
            return Cow::Borrowed(pieces);
        }
        let mut pieces = pieces.to_vec();
        for piece in &mut pieces {
            if let Some(image) = &mut piece.props.image {
                image.image = self.image(image.image);
            }
            self.moves(&mut piece.props);
        }
        Cow::Owned(pieces)
    }

    pub fn table_def(&self, id: TableId, table: &TableDef) -> TableDef {
        let mut table = table.clone();
        for row in &mut table.rows {
            row.id = self.row(id, row.id);
        }
        for column in &mut table.columns {
            column.id = self.column(id, column.id);
        }
        for merge in &mut table.merges {
            merge.row = self.row(id, merge.row);
            merge.column = self.column(id, merge.column);
        }
        table
    }
}

/// The blocks of a text as paragraphs with their numbers.
pub(super) fn paragraphs(blocks: &[Block]) -> impl Iterator<Item = (BlockId, &Paragraph)> {
    let blocks = blocks.iter();
    blocks.filter_map(|block| Some((block.id, block.as_paragraph()?)))
}
