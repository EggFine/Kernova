//! The file as it was read, with the numbers that its parts have in the
//! document.

use super::changes::MoveNames;
use super::names::{Names, paragraphs, texts};
use super::props::{FileIds, Format, Said};
use super::weave::At;
use crate::import::Read;
use crate::import::trace::{ParagraphTrace, Piece, TableTrace, TextTrace};
use kernova_document::{
    BlockId, Document, ImageData, ImageId, LineId, ListId, ListRef, PageEdge, PageKind,
    PageStories, Paragraph, ParagraphFormat, ParagraphWas, Section, SectionId, StoryId, StyleId,
    TableDef, TableId, TableRow, TrackedEdit,
};
use kernova_ooxml::tree::{Elem, Scope};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) struct Base<'t> {
    pub read: &'t Read,
    pub names: Names,
    pub texts: Vec<BaseText<'t>>,
    /// The file's sections in order, the last one last.
    pub sections: Vec<BaseSection<'t>>,
    /// Paragraphs the document has and the file does not: in a cell without
    /// any, or after a table that ends a text.
    pub added: HashMap<BlockId, Paragraph>,
    /// A `w:numId` of each list.
    pub lists: HashMap<ListId, i64>,
    /// Pictures of the document that the file has under another number.
    same_pictures: HashMap<ImageId, ImageId>,
}

pub(super) struct BaseSection<'t> {
    pub id: SectionId,
    /// Its settings, but for the headers and footers.
    pub def: Section,
    /// The headers and footers it names, by what they are in the document;
    /// `None` for one that is no longer in it.
    pub stories: Vec<(PageEdge, PageKind, Option<StoryId>)>,
    pub elem: Option<&'t Elem>,
    /// Whether it is the last section and stands in the last paragraph, not
    /// after it.
    pub is_inside: bool,
}

/// The body, a header or a footer.
pub(super) struct BaseText<'t> {
    pub index: usize,
    pub part: &'t str,
    /// The root of the part, or the comment in it.
    pub root: &'t Elem,
    pub is_comment: bool,
    /// What it is in the document, if it is still in it.
    pub story: Option<StoryId>,
    /// The paragraphs in the order the file has them.
    pub paragraphs: Vec<BaseParagraph<'t>>,
    /// The same in the order the document has them.
    pub order: Vec<usize>,
    pub tables: Vec<BaseTable<'t>>,
    /// All of its letters, for looking for text that was copied.
    letters: OnceCell<Letters>,
    /// The place of each table among the tables, and the paragraphs in its
    /// cells in the order the document has them.
    by_table: OnceCell<HashMap<TableId, (usize, Vec<usize>)>>,
    /// The paragraphs with each text.
    by_text: OnceCell<HashMap<String, Vec<usize>>>,
    /// Where its paragraphs start in the part.
    pub starts: HashSet<usize>,
}

pub(super) struct BaseParagraph<'t> {
    pub id: BlockId,
    pub elem: &'t Elem,
    pub trace: &'t ParagraphTrace,
    /// Its text by what shows it, with the document's numbers of pictures.
    pub pieces: Cow<'t, [Piece]>,
    pub paragraph: Paragraph,
}

pub(super) struct BaseTable<'t> {
    pub id: TableId,
    pub elem: &'t Elem,
    pub trace: &'t TableTrace,
    pub def: TableDef,
    /// The elements of its rows and cells by where they start.
    pub inside: HashMap<usize, &'t Elem>,
}

/// The text of paragraphs, for finding parts of it.
struct Letters {
    text: String,
    /// Where each paragraph starts.
    starts: Vec<usize>,
    /// Where any [`GRAM`] letters are in the text, by what they are.
    grams: Vec<(u32, u32)>,
}

/// How many letters a text has at least that is looked for.
pub(super) const GRAM: usize = 4;

/// Numbers for each [`GRAM`] letters of a text in a row, and where they are.
fn grams(text: &str) -> impl Iterator<Item = (u32, u32)> {
    let mut last = [(0, '\0'); GRAM];
    let places = text.char_indices().enumerate();
    places.filter_map(move |(n, place)| {
        last.rotate_left(1);
        last[GRAM - 1] = place;
        let number = last.iter().fold(0x811c_9dc5, |number: u32, (_, ch)| {
            (number ^ u32::from(*ch)).wrapping_mul(0x0100_0193)
        });
        (n + 1 >= GRAM).then_some((number, last[0].0 as u32))
    })
}

impl Letters {
    fn of(paragraphs: &[BaseParagraph<'_>]) -> Letters {
        let mut text = String::new();
        let mut starts = Vec::with_capacity(paragraphs.len());
        for paragraph in paragraphs {
            starts.push(text.len());
            for piece in paragraph.pieces.iter() {
                text.push_str(&piece.text);
            }
            // Nothing that is typed has this in it.
            text.push('\u{0}');
        }
        let mut grams: Vec<(u32, u32)> = grams(&text).collect();
        grams.sort_unstable();
        Letters {
            text,
            starts,
            grams,
        }
    }

    fn find(&self, text: &str) -> Vec<At> {
        // Those of its letters that come up least tell where to look.
        let places = |gram: u32| {
            let from = self.grams.partition_point(|(own, _)| *own < gram);
            let rest = &self.grams[from..];
            &rest[..rest.partition_point(|(own, _)| *own == gram)]
        };
        let rarest = grams(text)
            .map(|(gram, at)| (at as usize, places(gram)))
            .min_by_key(|(_, places)| places.len());
        let Some((at, places)) = rarest else {
            return Vec::new();
        };
        let found = places.iter().filter_map(|(_, place)| {
            let place = (*place as usize).checked_sub(at)?;
            let is_there = self.text.as_bytes()[place..].starts_with(text.as_bytes());
            is_there.then(|| self.place(place))
        });
        found.take(MAX_PLACES).collect()
    }

    /// The paragraph and the letter in it at a place of the text.
    fn place(&self, at: usize) -> At {
        let paragraph = self.starts.partition_point(|start| *start <= at) - 1;
        let before = &self.text[self.starts[paragraph]..at];
        (paragraph, before.chars().count())
    }
}

impl BaseParagraph<'_> {
    /// Whether a table has said something of it.
    pub fn is_spaced_by_table(&self) -> bool {
        self.trace.own != self.paragraph.props
    }

    /// How many letters it has.
    pub fn letters(&self) -> usize {
        let pieces = self.pieces.iter();
        pieces.map(|piece| piece.text.chars().count()).sum()
    }
}

/// The elements with a name by where they start.
fn index<'t>(elem: &'t Elem, names: &[&str], found: &mut HashMap<usize, &'t Elem>) {
    for child in elem.elements() {
        if names.contains(&child.name()) {
            found.insert(super::weave::start(child), child);
        }
        index(child, names, found);
    }
}

impl<'t> Base<'t> {
    pub fn new(read: &'t Read, numbers: &[u64], now: &Document) -> Base<'t> {
        let was = &read.document;
        let names = Names::new(was, numbers, now);
        let stories: HashMap<usize, StoryId> = (texts(was).into_iter())
            .map(|id| (id.start().map_or(0, |block| block.0 as usize), id))
            .collect();
        let traces = read.trace.texts.iter().enumerate();
        let texts: Vec<BaseText<'t>> = traces
            .map(|(index, trace)| {
                let story = stories.get(&index).copied();
                let blocks = story.and_then(|story| was.story(story)).unwrap_or_default();
                let places = read.places.get(index).map_or(&[][..], |places| places);
                // The document may have them in another order than the file.
                let mut given: HashMap<usize, (BlockId, &Paragraph)> = HashMap::new();
                for ((id, paragraph), place) in paragraphs(blocks).zip(places) {
                    if let Some(place) = place {
                        given.insert(*place, (id, paragraph));
                    }
                }
                BaseText::new(index, trace, &given, &names, was, story)
            })
            .collect();
        let body = texts.first();
        let own = |paragraph: &BaseParagraph<'t>| paragraph.elem.at(&["w:pPr", "w:sectPr"]);
        let sections = was.section_spans().into_iter().filter_map(|span| {
            let section = was.section(span.id)?;
            let id = names.section(span.id);
            let paragraphs = body.map_or(&[][..], |body| &body.paragraphs);
            let holder = paragraphs
                .iter()
                .find(|p| p.paragraph.section == Some(id) && id != SectionId::LAST);
            let last = || {
                let body = body?.root.child("w:body")?;
                body.elements().rev().find(|elem| elem.is("w:sectPr"))
            };
            let (elem, is_inside) = match id == SectionId::LAST {
                false => (holder.and_then(own), false),
                true => match last() {
                    Some(elem) => (Some(elem), false),
                    None => {
                        let last = paragraphs.last().filter(|p| p.paragraph.cell.is_none());
                        let elem = last.and_then(own);
                        (elem, elem.is_some())
                    }
                },
            };
            let mut def = section.clone();
            def.headers = PageStories::default();
            def.footers = PageStories::default();
            Some(BaseSection {
                id,
                def,
                stories: shown(section)
                    .map(|(edge, kind, story)| (edge, kind, names.story(story)))
                    .collect(),
                elem,
                is_inside,
            })
        });
        let sections = sections.collect();
        let mut added = HashMap::new();
        for (index, places) in read.places.iter().enumerate() {
            let blocks = stories.get(&index).and_then(|story| was.story(*story));
            for ((id, paragraph), place) in paragraphs(blocks.unwrap_or_default()).zip(places) {
                if place.is_none() {
                    added.insert(names.block(id), names.paragraph(paragraph));
                }
            }
        }
        let known: Vec<(ImageId, &ImageData)> = (was.images().iter())
            .map(|(id, image)| (names.image(*id), image))
            .collect();
        let known_ids: HashSet<ImageId> = known.iter().map(|(id, _)| *id).collect();
        let others = now
            .images()
            .iter()
            .filter(|(id, _)| !known_ids.contains(id));
        let same_pictures = others
            .filter_map(|(id, image)| {
                let same = known.iter().find(|(_, known)| known.bytes == image.bytes)?;
                Some((*id, same.0))
            })
            .collect();
        let lists = read.trace.lists.iter();
        let lists = lists
            .map(|(id, number)| (names.list(*id), *number))
            .collect();
        Base {
            read,
            names,
            texts,
            sections,
            added,
            lists,
            same_pictures,
        }
    }

    /// Whether a paragraph stands for nothing in the file, and need not.
    pub fn is_added(&self, id: BlockId, now: &Paragraph, is_last: bool) -> bool {
        let is_same = |was: &Paragraph| {
            was.is_empty()
                && now.is_empty()
                && now.comments.is_empty()
                && was.style == now.style
                && was.props == now.props
                && was.list == now.list
                && was.tracked == now.tracked
                && now.section.is_none()
        };
        let was = self.added.get(&id).filter(|was| is_same(was));
        was.is_some_and(|was| match (was.cell, now.cell) {
            (Some(was), Some(now)) => was == now,
            (None, None) => is_last,
            _ => false,
        })
    }

    /// The number that a text had when it was read.
    pub fn stories_of(&self, text: &BaseText<'_>) -> Option<StoryId> {
        let id = StoryId::starting_at(BlockId(u64::try_from(text.index).ok()?));
        self.read.document.story(id).is_some().then_some(id)
    }

    /// The document as the file is to say it: text in rows that were put in
    /// or taken out is marked as that too, but not where the file has that
    /// row without saying so of the text, or has the paragraph as it is.
    pub fn with_rows_marked<'d>(&self, now: &'d Document) -> Cow<'d, Document> {
        // Whether the file has said it of the row yet.
        let mut rows: HashMap<(TableId, LineId), bool> = HashMap::new();
        for (id, table) in now.tables() {
            for row in table.rows.iter().filter(|row| !row.tracked.is_empty()) {
                let is_known = self.has_row(*id, row);
                if !is_known || !self.says_only_of_row(*id, row) {
                    rows.insert((*id, row.id), is_known);
                }
            }
        }
        if rows.is_empty() {
            return Cow::Borrowed(now);
        }
        let paragraphs = self.texts.iter().flat_map(|text| &text.paragraphs);
        let there: HashMap<BlockId, &Paragraph> = paragraphs
            .map(|paragraph| (paragraph.id, &paragraph.paragraph))
            .collect();
        now.with_rows_marked(|id, paragraph, row| {
            let place = paragraph.cell.map(|cell| (cell.table, row.id));
            let is_known = place.and_then(|place| rows.get(&place));
            is_known.is_some_and(|is_known| {
                !is_known || there.get(&id).is_none_or(|was| *was != paragraph)
            }) && !self.is_added(id, paragraph, false)
        })
    }

    /// Whether the file has a row that was put in or taken out as this was.
    fn has_row(&self, table: TableId, row: &TableRow) -> bool {
        let mut tables = self.texts.iter().filter_map(|text| text.table(table));
        let rows = tables.next().map(|table| &table.def.rows);
        let mut rows = rows.into_iter().flatten();
        rows.any(|was| was.id == row.id && was.tracked == row.tracked)
    }

    /// Whether the file says that a row that it has was put in or taken out,
    /// but not of the text in it.
    fn says_only_of_row(&self, table: TableId, row: &TableRow) -> bool {
        let mut texts = self.texts.iter();
        let Some(text) = texts.find(|text| text.table(table).is_some()) else {
            return false;
        };
        let is_said = |put_in: Option<&TrackedEdit>, taken_out: Option<&TrackedEdit>| {
            (put_in.is_some() || row.inserted().is_none())
                && (taken_out.is_some() || row.deleted().is_none())
        };
        let is_unsaid = |paragraph: &&Paragraph| {
            let mut runs = paragraph.runs.iter().map(|run| &run.props);
            !is_said(paragraph.mark_inserted(), paragraph.mark_deleted())
                || runs.any(|props| !is_said(props.inserted(), props.deleted()))
        };
        let paragraphs = text.in_table(table).iter();
        let paragraphs = paragraphs.map(|b| &text.paragraphs[*b].paragraph);
        // An empty paragraph may be one that a cell is only given here.
        let (empty, others): (Vec<&Paragraph>, Vec<&Paragraph>) = paragraphs
            .filter(|p| p.cell.is_some_and(|cell| cell.row == row.id))
            .partition(|p| p.is_empty());
        match others.is_empty() {
            true => empty.iter().all(is_unsaid),
            false => others.iter().any(is_unsaid),
        }
    }

    /// The names that moves have in the file.
    pub fn moves(&self) -> MoveNames {
        let moves = self.read.moves.iter();
        let moves = moves.map(|(id, name)| (self.names.moved(*id).0, name.clone()));
        MoveNames(moves.collect())
    }

    /// The number that a picture of the document has in the file.
    pub fn canonical(&self, id: ImageId) -> ImageId {
        self.same_pictures.get(&id).copied().unwrap_or(id)
    }

    /// The parts of the file's pictures.
    pub fn pictures(&self) -> HashMap<ImageId, String> {
        let pictures = self.read.pictures.iter();
        pictures
            .map(|(id, part)| (self.names.image(*id), part.clone()))
            .collect()
    }

    /// The highest number of a drawing in the file.
    pub fn last_drawing(&self) -> u32 {
        let mut last = 0;
        for text in &self.texts {
            text.root.walk(&mut |elem| {
                if elem.is("wp:docPr") {
                    let id = elem.attr("id").and_then(|id| id.trim().parse::<u32>().ok());
                    last = last.max(id.filter(|id| *id < MAX_DRAWING).unwrap_or(0));
                } else if elem.name().starts_with("v:") {
                    let id = elem.attr("id").and_then(super::objects::shape_number);
                    last = last.max(id.filter(|id| *id < MAX_DRAWING).unwrap_or(0));
                }
            });
        }
        last
    }

    /// Whether it is a paragraph's style that puts it in its list.
    fn is_listed_by_style(paragraph: &BaseParagraph<'_>) -> bool {
        paragraph.trace.styled_list && paragraph.paragraph.list.is_some()
    }

    /// The list a paragraph has to say it is in.
    fn says_list(
        &self,
        style: &StyleId,
        list: Option<ListRef>,
        ids: &HashMap<ListId, i64>,
    ) -> Option<(i64, u8)> {
        match list {
            Some(list) => Some((*ids.get(&list.list)?, list.level)),
            None => self.read.numbered.contains(style).then_some((0, 0)),
        }
    }

    /// What a paragraph of the file says of itself, or what it says with its
    /// table for one that is still in that.
    pub fn said<'p>(
        &self,
        paragraph: &'p BaseParagraph<'_>,
        now: &Paragraph,
        file: &FileIds,
    ) -> Said<'p> {
        let is_by_style = Self::is_listed_by_style(paragraph);
        let ids = &self.lists;
        let props = match file.is_unspaced(paragraph, now) {
            true => &paragraph.trace.own,
            false => &paragraph.paragraph.props,
        };
        let paragraph = &paragraph.paragraph;
        let says_list = |style: &StyleId, list: Option<ListRef>| {
            let is_by_style = is_by_style && paragraph.list == list && paragraph.style == *style;
            (!is_by_style)
                .then(|| self.says_list(style, list, ids))
                .flatten()
        };
        Said {
            format: Format {
                style: &paragraph.style,
                props,
                list: says_list(&paragraph.style, paragraph.list),
            },
            mark: [paragraph.mark_inserted(), paragraph.mark_deleted()],
            before: formatted(paragraph).map(|was| {
                let ParagraphFormat { style, props, list } = &was.format;
                let list = says_list(style, *list);
                (&was.by, Format { style, props, list })
            }),
        }
    }

    /// What one that goes on from it has to say.
    pub fn says<'p>(
        &self,
        from: Option<&'p BaseParagraph<'_>>,
        now: &'p Paragraph,
        ids: &FileIds,
    ) -> Said<'p> {
        let says_list = |style: &StyleId, list: Option<ListRef>| {
            let is_by_style = from.is_some_and(|from| {
                Self::is_listed_by_style(from)
                    && from.paragraph.list == list
                    && from.paragraph.style == *style
                    && !ids.is_changed(list)
            });
            (!is_by_style)
                .then(|| self.says_list(style, list, &ids.lists))
                .flatten()
        };
        Said {
            format: Format {
                style: &now.style,
                props: &now.props,
                list: says_list(&now.style, now.list),
            },
            mark: [now.mark_inserted(), now.mark_deleted()],
            before: formatted(now).map(|was| {
                let ParagraphFormat { style, props, list } = &was.format;
                // What its table said of it, it need not have said.
                let from = from.filter(|from| {
                    ids.is_unspaced(from, now)
                        && !ids.is_unspaced_as(from, now, style)
                        && from.paragraph.props == *props
                });
                let format = Format {
                    style,
                    props: from.map_or(props, |from| &from.trace.own),
                    list: says_list(style, *list),
                };
                (&was.by, format)
            }),
        }
    }

    /// Where the file shows a picture, of the text `near` if it does: the
    /// text, the paragraph and the letter.
    pub fn shows(&self, id: ImageId, near: usize) -> Option<(&BaseText<'t>, usize, usize)> {
        let near = self.texts.get(near).into_iter();
        near.chain(&self.texts).find_map(|text| {
            let (b, letter) = text.shows(id)?;
            Some((text, b, letter))
        })
    }
}

/// How a paragraph was formatted before, unless that is how it is formatted.
pub(super) fn formatted(paragraph: &Paragraph) -> Option<&ParagraphWas> {
    let was = paragraph.formatted()?;
    (was.format != ParagraphFormat::of(paragraph)).then_some(was)
}

/// The headers and footers a section names.
pub(super) fn shown(section: &Section) -> impl Iterator<Item = (PageEdge, PageKind, StoryId)> + '_ {
    [PageEdge::Header, PageEdge::Footer]
        .into_iter()
        .flat_map(move |edge| {
            let kinds = [PageKind::Even, PageKind::Usual, PageKind::First].into_iter();
            kinds.filter_map(move |kind| Some((edge, kind, section.stories(edge).get(kind)?)))
        })
}

/// How many places with the same text are looked at.
const MAX_PLACES: usize = 64;

/// Drawings numbered from here on are of careless generators: counting on
/// from them would soon be too much.
const MAX_DRAWING: u32 = 1 << 30;

impl<'t> BaseText<'t> {
    fn new(
        index_of: usize,
        trace: &'t TextTrace,
        given: &HashMap<usize, (BlockId, &Paragraph)>,
        names: &Names,
        was: &Document,
        story: Option<StoryId>,
    ) -> BaseText<'t> {
        let whole = &trace.tree.root;
        let own = (trace.comment).and_then(|place| {
            whole
                .elements()
                .find(|elem| super::weave::start(elem) == place)
        });
        let root = own.unwrap_or(whole);
        let mut elems = HashMap::new();
        index(root, &["w:p", "w:tbl"], &mut elems);
        let mut order: Vec<usize> = Vec::new();
        let paragraphs = trace.paragraphs.iter().enumerate();
        let paragraphs: Vec<BaseParagraph<'t>> = paragraphs
            .filter_map(|(place, paragraph)| {
                let (id, given) = given.get(&place)?;
                Some(BaseParagraph {
                    id: names.block(*id),
                    elem: elems.get(&paragraph.place.start)?,
                    trace: paragraph,
                    pieces: names.pieces(&paragraph.pieces),
                    paragraph: names.paragraph(given),
                })
            })
            .collect();
        let starts = paragraphs
            .iter()
            .map(|p| super::weave::start(p.elem))
            .collect();
        let by_id: HashMap<BlockId, usize> = (paragraphs.iter().enumerate())
            .map(|(b, paragraph)| (paragraph.id, b))
            .collect();
        let blocks = story.and_then(|story| was.story(story)).unwrap_or_default();
        order.extend(
            blocks
                .iter()
                .filter_map(|block| by_id.get(&names.block(block.id))),
        );
        let tables = trace.tables.iter().filter_map(|table| {
            let elem: &'t Elem = elems.get(&table.place.start)?;
            let mut inside = HashMap::new();
            index(elem, &["w:tr", "w:tc"], &mut inside);
            Some(BaseTable {
                id: names.table(table.id),
                elem,
                trace: table,
                def: names.table_def(table.id, was.table(table.id)?),
                inside,
            })
        });
        BaseText {
            index: index_of,
            part: &trace.part,
            root,
            is_comment: trace.comment.is_some(),
            story: story.and_then(|story| names.story(story)),
            paragraphs,
            order,
            tables: tables.collect(),
            letters: OnceCell::new(),
            by_text: OnceCell::new(),
            by_table: OnceCell::new(),
            starts,
        }
    }

    /// A text that is not from the file, which goes into `root`.
    pub fn empty(part: &'t str, root: &'t Elem) -> BaseText<'t> {
        BaseText {
            index: usize::MAX,
            part,
            root,
            is_comment: false,
            story: None,
            paragraphs: Vec::new(),
            order: Vec::new(),
            tables: Vec::new(),
            letters: OnceCell::new(),
            by_text: OnceCell::new(),
            by_table: OnceCell::new(),
            starts: HashSet::new(),
        }
    }

    pub fn scope(&self) -> &'t Arc<Scope> {
        self.root.scope()
    }

    fn by_table(&self, id: TableId) -> Option<&(usize, Vec<usize>)> {
        let by_table = self.by_table.get_or_init(|| {
            let tables = self.tables.iter().enumerate();
            let mut by_table: HashMap<TableId, (usize, Vec<usize>)> = tables
                .map(|(place, table)| (table.id, (place, Vec::new())))
                .collect();
            for b in &self.order {
                let cell = self.paragraphs[*b].paragraph.cell;
                if let Some((_, own)) = cell.and_then(|cell| by_table.get_mut(&cell.table)) {
                    own.push(*b);
                }
            }
            by_table
        });
        by_table.get(&id)
    }

    /// The table with this number.
    pub fn table(&self, id: TableId) -> Option<&BaseTable<'t>> {
        Some(&self.tables[self.by_table(id)?.0])
    }

    /// The paragraphs in a table's cells, in the order the document has
    /// them.
    pub fn in_table(&self, id: TableId) -> &[usize] {
        self.by_table(id).map_or(&[], |(_, own)| own)
    }

    /// The first places that have this text.
    pub fn find(&self, text: &str) -> Vec<At> {
        let letters = self.letters.get_or_init(|| Letters::of(&self.paragraphs));
        letters.find(text)
    }

    /// The paragraphs that have this text and nothing else.
    pub fn with_text(&self, text: &str) -> &[usize] {
        let by_text = self.by_text.get_or_init(|| {
            let mut by_text: HashMap<String, Vec<usize>> = HashMap::new();
            for (b, paragraph) in self.paragraphs.iter().enumerate() {
                let text = paragraph
                    .pieces
                    .iter()
                    .map(|piece| piece.text.as_str())
                    .collect();
                let places = by_text.entry(text).or_default();
                if places.len() < MAX_PLACES {
                    places.push(b);
                }
            }
            by_text
        });
        by_text.get(text).map_or(&[], Vec::as_slice)
    }

    fn shows(&self, id: ImageId) -> Option<At> {
        self.paragraphs
            .iter()
            .enumerate()
            .find_map(|(b, paragraph)| {
                let mut letter = 0;
                for piece in paragraph.pieces.iter() {
                    if piece
                        .props
                        .image
                        .as_ref()
                        .is_some_and(|image| image.image == id)
                    {
                        return Some((b, letter));
                    }
                    letter += piece.text.chars().count();
                }
                None
            })
    }
}
