//! Reading the paragraphs of `w:body`.

use super::comments::{Comments, is_comment_mark};
use super::fields::{hyperlink_instruction, page_field};
use super::numbering::{ListKey, Numbering};
use super::pictures::{Pictures, picture_part};
use super::props::RawParagraph;
use super::sections;
use super::styles::StyleSheet;
use super::trace::{CellTrace, ParagraphTrace, Piece, RowTrace, Span, TableTrace, Trace, place};
use super::tracked::{Tracking, changes_in, is_edit, is_move_mark};
use super::{Kept, Warning, Warnings};
use crate::package::Relationships;
use crate::units::parse_length;
use crate::xml::{Element, Node};
use kernova_document::{
    CellRef, DocumentBuilder, IMAGE_CHAR, ImageData, ImageId, InlineImage, ListId, ListRef, MoveId,
    NumberFormat, PageEdge, Paragraph, ParagraphFormat, ParagraphProps, Rare, Run, RunProps,
    Section, StoryId, StoryKind, StyleId, TableColumn, TableDef, TableRow, TrackedRow,
};
use kernova_ooxml::cards::{self, Card};
use kernova_ooxml::tree::Tree;
use std::collections::HashMap;
use std::sync::Arc;

/// Where a complex field (`w:fldChar`) is: in its instruction, whose text is
/// not shown, or in its result, which is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Instruction,
    Result,
}

#[derive(Debug)]
struct Field {
    phase: Phase,
    instruction: String,
    link: Option<String>,
    /// What it is to the document, which shows that and not the result in
    /// the file. The result says what it looks like.
    shows: Option<kernova_document::Field>,
    /// Whether it is in the text yet.
    shown: bool,
    /// Where it starts.
    span: Option<Span>,
}

impl Field {
    /// A field whose instruction comes to an end.
    fn begin_result(&mut self) {
        self.phase = Phase::Result;
        self.link = hyperlink_instruction(&self.instruction);
        self.shows = page_field(&self.instruction);
    }
}

/// Walks the body, and the headers and footers of its sections, adding
/// paragraphs, sections and lists to the builder.
pub(crate) struct BodyReader<'a, 'b> {
    pub builder: &'a mut DocumentBuilder,
    pub styles: &'a StyleSheet,
    pub numbering: Option<&'a Numbering>,
    /// The relationships of the part being read.
    pub(super) rels: Relationships,
    /// The package's pictures, read as they are shown.
    pub(super) pictures: Pictures<'a, 'b>,
    /// The pictures added to the document so far, by part name.
    picture_ids: HashMap<String, ImageId>,
    pub warnings: &'a mut Warnings,
    /// Height of a line, for spacing given in lines.
    pub line_pitch: f32,
    lists: HashMap<ListKey, ListId>,
    fields: Vec<Field>,
    /// The headers and footers read so far, by part name.
    page_texts: HashMap<String, Option<StoryId>>,
    /// Whether what is being read is one of them, or a comment.
    pub(super) is_beside_the_body: bool,
    pub(super) comments: Comments,
    pub(super) tracking: Tracking,
    /// Whether tracked changes to what is being read are kept. What a comment
    /// says has none.
    pub(super) tracks: bool,
    /// How much text was read.
    pub(super) letters: usize,
    /// The cell being read, and the style of its table.
    cell: Option<CellRef>,
    table_style: Option<String>,
    /// The number of cards made so far, which tells them apart.
    cards: usize,
    /// The numbers of footnotes and endnotes given out so far.
    notes: [usize; 2],
    note_text: HashMap<(bool, i64), Vec<kernova_document::scholar::NoteSpan>>,
    /// Says where everything stands, if that is asked for.
    pub trace: Option<Trace>,
    /// The element being read that shows something.
    at: Option<Span>,
    /// Whether what is inside it counts as it.
    is_whole: bool,
    /// The text of the paragraph being read, if it is traced.
    pieces: Vec<Piece>,
    /// What the alternatives being read are of.
    what: Option<(Card, Kept)>,
    /// The size of the paragraph's text where nothing else is said.
    font_size: f32,
}

/// What was found on the way.
pub(crate) struct Found {
    /// Where everything stands, if that was asked for.
    pub trace: Option<Trace>,
    /// The parts of the pictures.
    pub pictures: HashMap<ImageId, String>,
    /// The names of the moves.
    pub moves: HashMap<MoveId, String>,
}

impl<'a, 'b> BodyReader<'a, 'b> {
    pub fn new(
        builder: &'a mut DocumentBuilder,
        styles: &'a StyleSheet,
        numbering: Option<&'a Numbering>,
        rels: Relationships,
        pictures: Pictures<'a, 'b>,
        warnings: &'a mut Warnings,
        line_pitch: f32,
    ) -> Self {
        BodyReader {
            builder,
            styles,
            numbering,
            rels,
            pictures,
            picture_ids: HashMap::new(),
            warnings,
            line_pitch,
            lists: HashMap::new(),
            fields: Vec::new(),
            page_texts: HashMap::new(),
            is_beside_the_body: false,
            comments: Comments::default(),
            tracking: Tracking::default(),
            tracks: true,
            letters: 0,
            cell: None,
            table_style: None,
            cards: 0,
            notes: [0; 2],
            note_text: HashMap::new(),
            trace: None,
            at: None,
            is_whole: false,
            pieces: Vec::new(),
            what: None,
            font_size: 10.5,
        }
    }

    /// Reads the body. `final_section` is its last `w:sectPr`, which holds
    /// the settings of the last section.
    pub fn read(mut self, body: &Element, final_section: Option<&Element>) -> Found {
        for (end, rel) in [(false, "/footnotes"), (true, "/endnotes")] {
            if let Some(part) = self.rels.part_of_type(rel)
                && let Ok(Some(notes)) = self.pictures.package.read_xml(part)
            {
                for note in notes.elements() {
                    if let Some(id) = note
                        .attr("w:id")
                        .and_then(|v| v.parse::<i64>().ok())
                        .filter(|v| *v > 0)
                    {
                        let mut spans = vec![];
                        read_note(note, &mut spans);
                        if !spans.is_empty() {
                            self.note_text.insert((end, id), spans);
                        }
                    }
                }
            }
        }
        self.comments = self.comments(body);
        self.blocks(body);
        let comments = std::mem::take(&mut self.comments);
        comments.place_the_rest(&mut self.builder.paragraphs);
        if let Some(section) = final_section {
            self.builder.last_section = self.section(section);
        } else if let Some(last) = self.builder.paragraphs.last_mut()
            && let Some(id) = last.section.take()
            && let Some(section) = self.builder.sections.remove(&id)
        {
            // Careless generators end the last section like the others.
            self.builder.last_section = section;
        }
        if let Some(trace) = &mut self.trace {
            trace.end();
        }
        for (kind, count) in ["/footnotes", "/endnotes"].into_iter().zip(self.notes) {
            if count > 0
                && let Some(part) = self.rels.part_of_type(kind)
                && let Ok(Some(notes)) = self.pictures.package.read_xml(part)
            {
                self.warnings.keep(Kept::Revisions, changes_in(&notes));
            }
        }
        let pictures = self.picture_ids.into_iter();
        Found {
            trace: self.trace,
            pictures: pictures.map(|(part, id)| (id, part)).collect(),
            moves: self.tracking.names(),
        }
    }

    /// The settings of a section, with its headers and footers.
    fn section(&mut self, element: &Element) -> Section {
        let mut section = sections::section(element, self.warnings);
        for (edge, kind, id) in sections::page_texts(element) {
            let part = self.rels.by_id(id).filter(|rel| !rel.external);
            let Some(part) = part.map(|rel| rel.target.clone()) else {
                continue;
            };
            let story = match self.page_texts.get(&part) {
                Some(story) => *story,
                None => {
                    let story = self.page_text(&part, edge);
                    self.page_texts.insert(part, story);
                    story
                }
            };
            *section.stories_mut(edge).get_mut(kind) = story;
        }
        section
    }

    /// Reads a header or footer part.
    fn page_text(&mut self, part: &str, edge: PageEdge) -> Option<StoryId> {
        let root = match self.pictures.package.read(part) {
            Ok(Some(bytes)) => parse(part, &bytes, &mut self.trace),
            _ => None,
        };
        let Some(root) = root else {
            self.warnings.add(Warning::UnreadablePageTexts);
            return None;
        };
        if !root.is("w:hdr") && !root.is("w:ftr") {
            self.warnings.add(Warning::UnreadablePageTexts);
            if let Some(trace) = &mut self.trace {
                trace.cancel();
            }
            return None;
        }
        let rels = self.pictures.package.relationships(part);
        use kernova_document::Watermark;
        let mark = root
            .elements()
            .next()
            .filter(|p| is_watermark_paragraph(p))
            .and_then(|p| descendant(p, "v:shape"))
            .filter(|s| s.attr("id") == Some("KernovaWatermark"))
            .and_then(|s| s.child("v:textpath"))
            .and_then(|p| p.attr("string"))
            .and_then(|v| {
                [Watermark::Draft, Watermark::Confidential, Watermark::Sample]
                    .into_iter()
                    .find(|m| m.label() == v)
            });
        if let Some(mark) = mark {
            self.builder.settings.paper.watermark = Some(mark);
            if root.elements().count() == 1 {
                if let Some(trace) = &mut self.trace {
                    trace.cancel();
                }
                return None;
            }
        }
        let paragraphs = self.beside_the_body(rels.unwrap_or_default(), &root);
        if let Some(trace) = &mut self.trace {
            trace.end();
        }
        let kind = match edge {
            PageEdge::Header => StoryKind::Header,
            PageEdge::Footer => StoryKind::Footer,
        };
        Some(self.builder.add_story(kind, paragraphs))
    }

    /// Reads the paragraphs of a text beside the body, in a part with
    /// relationships of its own. What is being read of the body waits.
    pub(super) fn beside_the_body(
        &mut self,
        rels: Relationships,
        text: &Element,
    ) -> Vec<Paragraph> {
        let rels = std::mem::replace(&mut self.rels, rels);
        let body = std::mem::take(&mut self.builder.paragraphs);
        let fields = std::mem::take(&mut self.fields);
        let beside = self.tracking.beside();
        let tracking = std::mem::replace(&mut self.tracking, beside);
        self.is_beside_the_body = true;
        self.blocks(text);
        self.is_beside_the_body = false;
        self.fields = fields;
        self.tracking.go_on(tracking);
        self.rels = rels;
        std::mem::replace(&mut self.builder.paragraphs, body)
    }

    /// Block-level content: paragraphs, tables and their wrappers.
    fn blocks(&mut self, parent: &Element) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:p" if parent.name == "w:hdr" && is_watermark_paragraph(child) => (),
                "w:p" => self.paragraph(child),
                "w:tbl" => self.table(child),
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.blocks(content);
                    }
                }
                "w:customXml" | "w:smartTag" => self.blocks(child),
                // Not around paragraphs: each says so of itself.
                "w:ins" | "w:moveTo" => {
                    self.warnings.keep(Kept::Revisions, 1);
                    self.blocks(child);
                }
                "w:del" | "w:moveFrom" => {
                    self.warnings.keep(Kept::Revisions, 1);
                    self.comment_marks_in(child, 0);
                }
                _ if is_move_mark(child) => self.tracking.move_mark(child),
                _ if is_comment_mark(child) => self.comment_mark(child, 0),
                "w:altChunk" => self.warnings.keep(Kept::Files, 1),
                "mc:AlternateContent" => {
                    if let Some(content) = alternate(child) {
                        self.blocks(content);
                    }
                }
                _ => {}
            }
        }
    }

    /// A table: its grid, and the paragraphs of its cells. A table inside
    /// a cell becomes paragraphs of that cell.
    fn table(&mut self, element: &Element) {
        if self.cell.is_some() {
            self.warnings.add(Warning::NestedTables);
            self.table_tracked(element, true);
            let mut order = cells_and_marks(element);
            for row in table_rows(element) {
                for cell in row_cells(row) {
                    self.marks_up_to(&mut order, Some(cell));
                    self.blocks(cell);
                }
            }
            self.marks_up_to(&mut order, None);
            return;
        }
        self.table_tracked(element, false);
        let properties = element.child("w:tblPr");
        let style = properties
            .and_then(|pr| pr.child("w:tblStyle"))
            .and_then(|style| style.attr("w:val"))
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty());
        let borders = properties
            .and_then(|pr| pr.child("w:tblBorders"))
            .and_then(super::styles::borders_drawn)
            .or_else(|| self.styles.table_borders(style.as_deref()))
            .unwrap_or(false);
        let grid: Vec<f32> = element
            .child("w:tblGrid")
            .map(|grid| {
                grid.children_named("w:gridCol")
                    .map(|column| column.attr("w:w").and_then(parse_twips).unwrap_or(0.0))
                    .collect()
            })
            .unwrap_or_default();

        // Each row's cells with the grid columns they start at and span.
        let mut rows: Vec<GridRow> = table_rows(element)
            .map(|row| {
                let properties = row.child("w:trPr");
                let header = properties
                    .and_then(|pr| pr.child("w:tblHeader"))
                    .and_then(super::props::on_off)
                    .unwrap_or(false);
                let mut column = grid_count(properties, "w:gridBefore");
                let cells = row_cells(row)
                    .map(|cell| {
                        let span = cell
                            .child("w:tcPr")
                            .and_then(|pr| pr.child("w:gridSpan"))
                            .and_then(|span| span.attr("w:val"))
                            .and_then(|span| span.trim().parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, kernova_document::MAX_TABLE_SIZE);
                        let start = column;
                        column += span;
                        GridCell { cell, start, span }
                    })
                    .collect();
                let tracked = Rare::new(self.row_tracked(properties));
                GridRow {
                    row,
                    header,
                    tracked,
                    cells,
                }
            })
            .filter(|row| !row.cells.is_empty())
            .take(kernova_document::MAX_TABLE_SIZE + 1)
            .collect();
        let columns = rows
            .iter()
            .filter_map(|row| row.cells.last().map(|cell| cell.start + cell.span))
            .max()
            .unwrap_or(0)
            .max(grid.len());
        if rows.len() > kernova_document::MAX_TABLE_SIZE
            || columns > kernova_document::MAX_TABLE_SIZE
        {
            self.warnings.add(Warning::LargeTables);
            rows.truncate(kernova_document::MAX_TABLE_SIZE);
        }
        let columns = columns.min(kernova_document::MAX_TABLE_SIZE);
        if rows.is_empty() || columns == 0 {
            return;
        }
        // Columns the grid leaves out take the average width of the others.
        let known: Vec<f32> = grid.iter().copied().filter(|w| *w > 0.0).collect();
        let fallback = if known.is_empty() {
            72.0
        } else {
            known.iter().sum::<f32>() / known.len() as f32
        };
        let table = TableDef {
            margin: properties.and_then(|props| {
                let at = props.child("w:tblpPr")?;
                if columns != 1
                    || at.attr("w:horzAnchor")? != "margin"
                    || at.attr("w:vertAnchor")? != "margin"
                    || !rows.iter().all(|r| {
                        r.cells[0]
                            .cell
                            .child("w:tcPr")
                            .and_then(|pr| pr.child("w:textDirection"))
                            .and_then(|dir| dir.attr("w:val"))
                            == Some("tbRl")
                    })
                {
                    return None;
                }
                let x = parse_length(at.attr("w:tblpX")?, 20.0)?;
                let y = parse_length(at.attr("w:tblpY")?, 20.0)?;
                (x.is_finite() && y.is_finite() && x + grid.first()? <= 0.0)
                    .then_some(kernova_document::MarginTable { x, y })
            }),
            columns: (0..columns)
                .map(|index| TableColumn {
                    id: index as u64,
                    width: grid
                        .get(index)
                        .copied()
                        .filter(|w| *w > 0.0)
                        .unwrap_or(fallback),
                })
                .collect(),
            rows: rows
                .iter()
                .enumerate()
                .map(|(index, row)| TableRow {
                    id: index as u64,
                    header: row.header,
                    tracked: row.tracked.clone(),
                })
                .collect(),
            borders,
            merges: Vec::new(),
        };
        // Cells merged across with w:gridSpan, and down with w:vMerge: a cell
        // that continues the merge above it adds a row to it.
        let mut areas: Vec<kernova_document::Area> = Vec::new();
        let mut open: HashMap<usize, usize> = HashMap::new();
        let mut continuing = std::collections::HashSet::new();
        for (row_index, row) in rows.iter().enumerate() {
            let mut still_open = HashMap::new();
            for &GridCell { cell, start, span } in &row.cells {
                if start >= columns {
                    continue;
                }
                let end = (start + span).min(columns);
                let merge = cell.child("w:tcPr").and_then(|pr| pr.child("w:vMerge"));
                let restart = merge
                    .and_then(|merge| merge.attr("w:val"))
                    .is_some_and(|value| value.trim() == "restart");
                if merge.is_some() && !restart {
                    let above = open.get(&start).copied().filter(|&ix| {
                        let (rows, spanned): &kernova_document::Area = &areas[ix];
                        *spanned == (start..end) && rows.end == row_index
                    });
                    if let Some(ix) = above {
                        areas[ix].0.end = row_index + 1;
                        still_open.insert(start, ix);
                        continuing.insert((row_index, start));
                        continue;
                    }
                }
                if restart || end - start > 1 {
                    areas.push((row_index..row_index + 1, start..end));
                    if restart {
                        still_open.insert(start, areas.len() - 1);
                    }
                }
            }
            open = still_open;
        }
        let mut table = table;
        table.set_areas(areas);
        if !table.is_valid() {
            table.merges.clear();
            self.warnings.add(Warning::MergedCells);
        }
        let id = self.builder.add_table(table);
        if let Some(trace) = self.trace.as_mut().and_then(Trace::text) {
            let cells = |row: &GridRow<'_>| {
                let cells = row.cells.iter().filter(|cell| cell.start < columns);
                let cells = cells.filter_map(|cell| {
                    Some(CellTrace {
                        place: place(cell.cell)?,
                        columns: cell.start..(cell.start + cell.span).min(columns),
                    })
                });
                cells.collect()
            };
            let rows = rows.iter().filter_map(|row| {
                Some(RowTrace {
                    place: place(row.row)?,
                    cells: cells(row),
                })
            });
            let rows = rows.collect();
            if let Some(place) = place(element) {
                trace.tables.push(TableTrace { place, id, rows });
            }
        }
        self.table_style = style;
        let mut order = cells_and_marks(element);
        for (row_index, row) in rows.iter().enumerate() {
            for &GridCell { cell, start, .. } in &row.cells {
                // A cell under a merged cell shows nothing unless it has
                // text, which goes into the merged cell.
                if start >= columns || (continuing.contains(&(row_index, start)) && !has_text(cell))
                {
                    continue;
                }
                self.marks_up_to(&mut order, Some(cell));
                self.cell = Some(CellRef {
                    table: id,
                    row: row_index as u64,
                    column: start as u64,
                });
                self.blocks(cell);
            }
        }
        self.cell = None;
        self.table_style = None;
        self.marks_up_to(&mut order, None);
    }

    /// Takes in the marks of comments between the cells of a table and in
    /// those left out, up to a cell or to the table's end.
    fn marks_up_to(&mut self, order: &mut std::vec::IntoIter<&Element>, cell: Option<&Element>) {
        for element in order.by_ref() {
            if is_comment_mark(element) {
                self.comment_mark(element, 0);
            } else if cell.is_some_and(|cell| std::ptr::eq(cell, element)) {
                return;
            } else {
                self.comment_marks_in(element, 0);
            }
        }
    }

    fn paragraph(&mut self, p: &Element) {
        let ppr = p.child("w:pPr");
        let raw = ppr.map(RawParagraph::parse).unwrap_or_default();
        let (format, own) = self.paragraph_format(&raw);
        let ParagraphFormat { style, props, list } = format;
        let mut paragraph = Paragraph {
            style,
            props,
            list,
            cell: self.cell,
            section: None,
            tracked: Default::default(),
            comments: Default::default(),
            runs: Vec::new(),
        };
        self.paragraph_tracked(ppr, &mut paragraph);
        let base = RunProps::default();
        self.font_size = self.styles.font_size(&paragraph.style);
        self.inline(p, &mut paragraph, &base, None);
        self.paragraph_moved(ppr, &mut paragraph);
        let pieces = std::mem::take(&mut self.pieces);
        if let Some(trace) = self.trace.as_mut().and_then(Trace::text)
            && let Some(place) = place(p)
        {
            trace.paragraphs.push(ParagraphTrace {
                place,
                pieces,
                own,
                styled_list: raw.num.and_then(|num| num.num_id).is_none(),
            });
        }
        // Results may run over several paragraphs (a table of contents
        // does), instructions do not: one still open is a field that never
        // ends, which must not hide the rest of the document.
        self.fields.retain(|field| field.phase == Phase::Result);
        // Sections end only in paragraphs of the body, not of tables.
        let ends = ppr.and_then(|ppr| ppr.child("w:sectPr"));
        if let Some(section) = ends.filter(|_| self.cell.is_none() && !self.is_beside_the_body) {
            let section = self.section(section);
            paragraph.section = Some(self.builder.add_section(section));
        }
        self.builder.paragraphs.push(paragraph);
    }

    /// The style, settings and list that paragraph properties give where they
    /// are.
    pub(super) fn paragraph_format(
        &mut self,
        raw: &RawParagraph,
    ) -> (ParagraphFormat, ParagraphProps) {
        let style = self.styles.paragraph_style(raw.style.as_deref());
        let mut props = raw.resolve(self.styles.font_size(&style), self.line_pitch);
        let own = props.clone();
        if self.cell.is_some() {
            let table = self
                .styles
                .table_paragraph(self.table_style.as_deref(), &style);
            props.space_before = props.space_before.or(table.space_before);
            props.space_after = props.space_after.or(table.space_after);
            props.line_spacing = props.line_spacing.or(table.line_spacing);
        }
        let list = self.list(raw, &style);
        (ParagraphFormat { style, props, list }, own)
    }

    /// The list a paragraph belongs to, from its own `w:numPr` or its
    /// style's.
    fn list(&mut self, raw: &RawParagraph, style: &StyleId) -> Option<ListRef> {
        let numbering = self.numbering?;
        let from_style = self.styles.numbering(style);
        let direct = raw.num;
        let num_id = direct
            .and_then(|num| num.num_id)
            .or_else(|| from_style.and_then(|num| num.num_id))?;
        let (key, def) = numbering.list(num_id)?;
        let level = direct
            .and_then(|num| num.level)
            .or_else(|| {
                let styles = self.styles;
                numbering.level_for_style(num_id, |id| styles.mapped(id) == Some(style))
            })
            .or_else(|| from_style.and_then(|num| num.level))
            .unwrap_or(0);
        let builder = &mut *self.builder;
        let list = *self
            .lists
            .entry(key)
            .or_insert_with(|| builder.add_list(def));
        if let Some(trace) = &mut self.trace {
            trace.lists.entry(list).or_insert(num_id);
        }
        Some(ListRef { list, level })
    }

    fn in_instruction(&self) -> bool {
        self.fields
            .iter()
            .any(|field| field.phase == Phase::Instruction)
    }

    /// The link of the innermost field result that is a hyperlink.
    fn field_link(&self) -> Option<&str> {
        self.fields
            .iter()
            .rev()
            .filter(|field| field.phase == Phase::Result)
            .find_map(|field| field.link.as_deref())
    }

    /// Adds text with the run's formatting, unless a field instruction
    /// hides it.
    fn emit(&mut self, out: &mut Paragraph, text: &str, props: &RunProps, link: Option<&str>) {
        if text.is_empty() || self.in_instruction() {
            return;
        }
        let mut props = props.clone();
        props.link = link.or_else(|| self.field_link()).map(str::to_owned);
        if !self.is_beside_the_body {
            props.comments = self.comments.on_text();
        }
        self.tracking.on_text(&mut props);
        // A field the document works out takes the place of its result.
        let shows = |field: &&mut Field| field.shows.is_some();
        let run = match self.fields.iter_mut().find(shows) {
            Some(field) if field.shown => return,
            Some(field) => {
                field.shown = true;
                props.image = None;
                props.wrap_polygon = None;
                props.field = field.shows;
                Run::styled(IMAGE_CHAR.to_string(), props)
            }
            None => Run::styled(text, props),
        };
        if self.trace.is_some()
            && let Some(span) = self.at.clone()
        {
            self.pieces.push(Piece {
                span,
                text: run.text.clone(),
                props: run.props.clone(),
            });
        }
        self.letters += run.text.len();
        out.push(run);
    }

    /// Reads something that shows as `element`.
    fn within(&mut self, element: &Element, read: impl FnOnce(&mut Self)) {
        if self.is_whole {
            return read(self);
        }
        self.at = place(element);
        read(self);
        self.at = None;
    }

    /// Reads something whose parts cannot be told from each other outside
    /// it.
    fn as_whole(&mut self, element: &Element, read: impl FnOnce(&mut Self)) {
        self.within(element, |reader| {
            let was_whole = std::mem::replace(&mut reader.is_whole, true);
            read(reader);
            reader.is_whole = was_whole;
        });
    }

    /// Ends the innermost field. One without a result to stand in for goes
    /// into the text here.
    fn end_field(&mut self, out: &mut Paragraph, props: &RunProps, link: Option<&str>) {
        if let Some(field) = self.fields.last_mut()
            && field.phase == Phase::Instruction
        {
            field.begin_result();
        }
        if self
            .fields
            .last()
            .is_some_and(|field| field.shows.is_some())
        {
            self.emit(out, "0", props, link);
        }
        let field = self.fields.pop();
        // What is shown stands for all of the field.
        if let Some(field) = field.filter(|field| field.shown)
            && let Some(piece) = (self.pieces.iter_mut().rev())
                .find(|piece| piece.props.field.is_some() && field.shows == piece.props.field)
            && let (Some(start), Some(end)) = (field.span, &self.at)
        {
            piece.span = start.start.min(piece.span.start)..end.end.max(piece.span.end);
        }
    }

    /// Puts a card into the text for something Kernova has no place for.
    fn card(
        &mut self,
        element: &Element,
        size: Option<(f64, f64)>,
        floating: bool,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        let (card, kept) = self.what.unwrap_or_else(|| what_it_is(element));
        self.warnings.keep(kept, 1);
        self.warnings.keep(Kept::Revisions, changes_in(element));
        // Beside the text it takes up no place in it. On every page a card
        // would only be in the way.
        if floating && self.is_beside_the_body {
            return;
        }
        let (width, height) = match size {
            _ if floating => FLOATING_CARD,
            Some((width, height)) if width >= 1.0 && height >= 1.0 => (width, height),
            _ => (144.0, 108.0),
        };
        let emu = |points: f64| (points.min(MAX_EXTENT) * EMU_PER_POINT) as i64;
        let pixels = cards::size(emu(width), emu(height));
        self.cards += 1;
        let picture = cards::draw(card, pixels, &self.cards.to_string());
        self.show_card(picture, (width, height), out, props, link);
    }

    /// The mark of a footnote, or of an endnote.
    fn note(
        &mut self,
        element: &Element,
        is_endnote: bool,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        let kept = [Kept::Footnotes, Kept::Endnotes][usize::from(is_endnote)];
        self.warnings.keep(kept, 1);
        let own_mark = element
            .attr("w:customMarkFollows")
            .is_some_and(|on| kernova_ooxml::values::is_true(on.trim()));
        let number = &mut self.notes[usize::from(is_endnote)];
        let label = if own_mark {
            "*".to_owned()
        } else {
            *number += 1;
            match is_endnote {
                true => NumberFormat::LowerRoman.write(*number as u32),
                false => number.to_string(),
            }
        };
        self.cards += 1;
        let mut annotated = props.clone();
        if let Some(id) = element.attr("w:id").and_then(|v| v.parse::<i64>().ok())
            && let Some(spans) = self.note_text.remove(&(is_endnote, id))
        {
            annotated.typography_mut().content = Some(kernova_document::scholar::Content::Note {
                end: is_endnote,
                spans,
            });
        }
        let props = &annotated;
        let picture = cards::draw_note(&label, &self.cards.to_string());
        let Some(data) = ImageData::from_bytes(picture) else {
            return;
        };
        let height = f64::from(props.font_size.unwrap_or(self.font_size)).clamp(4.0, 200.0);
        let width = height * f64::from(data.width) / f64::from(data.height.max(1));
        self.show_card(data.bytes.to_vec(), (width, height), out, props, link);
    }

    fn show_card(
        &mut self,
        picture: Vec<u8>,
        (width, height): (f64, f64),
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        let Some(data) = ImageData::from_bytes(picture) else {
            return;
        };
        let mut props = props.clone();
        props.image = Some(Box::new(InlineImage {
            placement: None,
            image: self.builder.add_image(data),
            width: width.min(MAX_EXTENT) as f32,
            height: height.min(MAX_EXTENT) as f32,
        }));
        self.emit(out, &IMAGE_CHAR.to_string(), &props, link);
    }

    /// A DrawingML drawing: a picture becomes an image; charts, shapes and
    /// text boxes become cards.
    fn drawing(
        &mut self,
        drawing: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        for frame in drawing.elements() {
            let floating = frame.is("wp:anchor");
            if !floating && !frame.is("wp:inline") {
                continue;
            }
            let size = frame.child("wp:extent").and_then(|extent| {
                let emu = |name: &str| extent.attr(name)?.trim().parse::<f64>().ok();
                Some((emu("cx")? / EMU_PER_POINT, emu("cy")? / EMU_PER_POINT))
            });
            // A picture among shapes is not all there is to see.
            let picture = descendant(frame, "a:graphicData")
                .and_then(|data| data.child("pic:pic"))
                .and_then(|picture| descendant(picture, "a:blip"))
                .and_then(|blip| blip.attr("r:embed").or_else(|| blip.attr("r:link")));
            let placement = floating.then(|| crate::anchor::read(frame)).flatten();
            let mut drawing_props = props.clone();
            if placement.is_some_and(|pos| pos.wrap.uses_contour()) {
                drawing_props.wrap_polygon = crate::anchor::edited_outline(frame).map(Arc::new);
            }
            let shown = picture.and_then(|id| {
                self.show_picture(id, size, placement, out, &drawing_props, link, Some(frame))
            });
            match shown {
                Some(()) if floating && placement.is_none() => {
                    self.warnings.add(Warning::FloatingImages)
                }
                Some(()) => {}
                None => self.card(frame, size, floating, out, props, link),
            }
        }
    }

    /// A VML picture, as older Word versions write: `v:imagedata` in a
    /// `v:shape` whose style gives its size.
    fn vml_picture(
        &mut self,
        pict: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        let shape = pict.child("v:shape");
        let data = shape.and_then(|shape| descendant(shape, "v:imagedata"));
        let size = shape.and_then(|shape| vml_size(shape.attr("style")?));
        let shown = data
            .and_then(|data| data.attr("r:id"))
            .and_then(|id| self.show_picture(id, size, None, out, props, link, None));
        if shown.is_none() {
            let shape = (pict.elements()).find(|shape| shape.attr("style").is_some());
            // A definition that nothing uses is not to be seen.
            let Some(style) = shape.and_then(|shape| shape.attr("style")) else {
                return;
            };
            let floating = style.split(';').any(|rule| {
                rule.split_once(':').is_some_and(|(name, value)| {
                    name.trim() == "position" && value.trim() == "absolute"
                })
            });
            self.card(pict, vml_size(style), floating, out, props, link);
        } else if data.is_some_and(vml_cropped) {
            self.warnings.add(Warning::CroppedPictures);
        }
    }

    /// Adds an image of the picture related as `id` at `size` in points, or
    /// its natural size. `None` if there is no such picture.
    #[allow(clippy::too_many_arguments)]
    fn show_picture(
        &mut self,
        id: &str,
        size: Option<(f64, f64)>,
        placement: Option<kernova_document::PicturePlacement>,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
        frame: Option<&Element>,
    ) -> Option<()> {
        let data = self.pictures.get(&self.rels, id, self.warnings)?;
        let fx = frame.map(drawing_effects).unwrap_or_default();
        let part = picture_part(&self.rels, id)?;
        let edited = if fx != Default::default() {
            self.pictures.preview(&data, fx)
        } else {
            None
        };
        if edited.is_none()
            && frame
                .and_then(|f| descendant(f, "a:srcRect"))
                .is_some_and(cropped)
        {
            self.warnings.add(Warning::CroppedPictures);
        }
        let image = if let Some(edited) = edited {
            self.builder.add_image(edited)
        } else {
            match self.picture_ids.get(part) {
                Some(image) => *image,
                None => {
                    let image = self.builder.add_image(data.clone());
                    self.picture_ids.insert(part.to_owned(), image);
                    image
                }
            }
        };
        let (width, height) = size
            .filter(|(width, height)| {
                width.is_finite() && height.is_finite() && *width > 0.0 && *height > 0.0
            })
            .map_or_else(
                || data.natural_size(),
                |(w, h)| (w.min(MAX_EXTENT) as f32, h.min(MAX_EXTENT) as f32),
            );
        let mut props = props.clone();
        props.image = Some(Box::new(InlineImage {
            placement,
            image,
            width,
            height,
        }));
        self.emit(out, &IMAGE_CHAR.to_string(), &props, link);
        Some(())
    }

    /// Run-level content of a paragraph or of a wrapper inside one.
    fn inline(
        &mut self,
        parent: &Element,
        out: &mut Paragraph,
        base: &RunProps,
        link: Option<&str>,
    ) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:r" => self.run(child, out, link),
                "w:hyperlink" => {
                    let target = self.hyperlink(child);
                    self.inline(child, out, base, target.as_deref().or(link));
                }
                _ if is_edit(child) => {
                    self.edited(child, |this| this.inline(child, out, base, link));
                }
                _ if is_move_mark(child) => self.tracking.move_mark(child),
                "w:smartTag" | "w:customXml" | "w:dir" | "w:bdo" => {
                    self.inline(child, out, base, link)
                }
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.inline(content, out, base, link);
                    }
                }
                "w:fldSimple" => {
                    if let Some(reference) = citation(child) {
                        let mut p = base.clone();
                        let text = reference.label(0);
                        p.typography_mut().content = Some(reference);
                        self.as_whole(child, |reader| reader.emit(out, &text, &p, link));
                        continue;
                    }
                    let mut field = Field {
                        phase: Phase::Instruction,
                        instruction: child.attr("w:instr").unwrap_or_default().to_owned(),
                        link: None,
                        shows: None,
                        shown: false,
                        span: place(child),
                    };
                    field.begin_result();
                    let is_shown = field.shows.is_some();
                    self.fields.push(field);
                    let mut read = |reader: &mut Self| {
                        reader.inline(child, out, base, link);
                        reader.end_field(out, base, link);
                    };
                    match is_shown {
                        true => self.as_whole(child, read),
                        false => read(self),
                    }
                }
                "mc:AlternateContent" => {
                    if let Some(content) = alternate(child) {
                        self.as_whole(child, |reader| reader.inline(content, out, base, link));
                    }
                }
                "m:oMath" | "m:oMathPara" => {
                    self.warnings.keep(Kept::Formulas, 1);
                    self.warnings.keep(Kept::Revisions, changes_in(child));
                    let mut text = String::new();
                    let mut p = base.clone();
                    if let Some(formula) = simple_math(child) {
                        text = formula.label(0);
                        p.typography_mut().content = Some(formula);
                    } else {
                        math_text(child, &mut text);
                    }
                    self.as_whole(child, |reader| reader.emit(out, &text, &p, link));
                }
                "w:commentRangeStart" | "w:commentRangeEnd" => self.comment_mark(child, out.len()),
                _ => {}
            }
        }
    }

    fn hyperlink(&self, element: &Element) -> Option<String> {
        let anchor = element
            .attr("w:anchor")
            .map(str::trim)
            .filter(|anchor| !anchor.is_empty());
        let target = element
            .attr("r:id")
            .and_then(|id| self.rels.by_id(id.trim()))
            .map(|rel| rel.target.as_str())
            .filter(|target| !target.is_empty());
        match (target, anchor) {
            (Some(target), Some(anchor)) => Some(format!("{target}#{anchor}")),
            (Some(target), None) => Some(target.to_owned()),
            (None, Some(anchor)) => Some(format!("#{anchor}")),
            (None, None) => None,
        }
    }

    fn run(&mut self, r: &Element, out: &mut Paragraph, link: Option<&str>) {
        let rpr = r.child("w:rPr");
        let (mut props, hidden) = rpr.map(|rpr| self.run_props(rpr)).unwrap_or_default();
        if let Some(rpr) = rpr {
            self.was_formatted(rpr, &mut props);
        }
        self.run_content(r, out, &props, link, hidden);
    }

    fn run_content(
        &mut self,
        r: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
        hidden: bool,
    ) {
        for child in r.elements() {
            self.within(child, |reader| {
                reader.run_element(child, out, props, link, hidden);
            });
        }
    }

    fn run_element(
        &mut self,
        child: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
        hidden: bool,
    ) {
        match child.name.as_str() {
            "w:delText" if !self.tracking.is_deleted() => {}
            "w:t" | "w:delText" => {
                let text = clean_text(&child.text());
                if hidden && !text.is_empty() && !self.in_instruction() {
                    self.warnings.add(Warning::HiddenText);
                }
                self.emit(out, &text, props, link);
            }
            "w:tab" | "w:ptab" => self.emit(out, "\t", props, link),
            "w:br" => {
                let text = match child.attr("w:type").map(str::trim) {
                    Some("page") => "\u{c}",
                    Some("column") => "\u{e}",
                    _ => "\n",
                };
                self.emit(out, text, props, link);
            }
            "w:cr" => self.emit(out, "\n", props, link),
            "w:noBreakHyphen" => self.emit(out, "-", props, link),
            "w:sym" => {
                let symbol = child
                    .attr("w:char")
                    .and_then(|code| u32::from_str_radix(code.trim(), 16).ok())
                    .and_then(char::from_u32)
                    .filter(|ch| !ch.is_control());
                if let Some(symbol) = symbol {
                    let mut props = props.clone();
                    if let Some(font) = child
                        .attr("w:font")
                        .map(str::trim)
                        .filter(|f| !f.is_empty())
                    {
                        props.font_family = Some(font.to_owned());
                    }
                    self.emit(out, symbol.encode_utf8(&mut [0; 4]), &props, link);
                }
            }
            "w:fldChar" => match child.attr("w:fldCharType").map(str::trim) {
                Some("begin") => self.fields.push(Field {
                    phase: Phase::Instruction,
                    instruction: String::new(),
                    link: None,
                    shows: None,
                    shown: false,
                    span: self.at.clone(),
                }),
                Some("separate") => {
                    if let Some(field) = self.fields.last_mut()
                        && field.phase == Phase::Instruction
                    {
                        field.begin_result();
                    }
                }
                Some("end") => self.end_field(out, props, link),
                _ => {}
            },
            "w:instrText" | "w:delInstrText" => {
                if let Some(field) = self.fields.last_mut()
                    && field.phase == Phase::Instruction
                {
                    field.instruction.push_str(&child.text());
                }
            }
            "w:drawing" => self.drawing(child, out, props, link),
            "w:pict" => self.vml_picture(child, out, props, link),
            "w:object" | "w:contentPart" => {
                let shape = child.elements().find(|shape| shape.attr("style").is_some());
                let size = shape.and_then(|shape| vml_size(shape.attr("style")?));
                self.card(child, size, false, out, props, link);
            }
            "w:footnoteReference" => self.note(child, false, out, props, link),
            "w:endnoteReference" => self.note(child, true, out, props, link),
            "w:commentReference" => self.comment_mark(child, out.len()),
            "w:ruby" => {
                if let Some(base) = child.child("w:rubyBase") {
                    if let Some(rt) = child.child("w:rt").and_then(|rt| descendant(rt, "w:t")) {
                        let mut props = props.clone();
                        props.typography_mut().ruby = Some(rt.text());
                        self.as_whole(child, |reader| {
                            for r in base.elements().filter(|e| e.is("w:r")) {
                                reader.run_content(r, out, &props, link, hidden);
                            }
                        });
                    } else {
                        self.as_whole(child, |reader| reader.inline(base, out, props, link));
                    }
                }
            }
            "mc:AlternateContent" => {
                // The other alternatives may tell more of what it is than
                // the one that is read.
                let what = what_it_is(child);
                if let Some(content) = alternate(child) {
                    self.as_whole(child, |reader| {
                        let outer = reader.what.replace(what);
                        reader.run_content(content, out, props, link, hidden);
                        reader.what = outer;
                    });
                }
            }
            _ => {}
        }
    }
}

/// A row of a table as read, before it is placed in the grid.
struct GridRow<'e> {
    row: &'e Element,
    header: bool,
    tracked: Rare<TrackedRow>,
    cells: Vec<GridCell<'e>>,
}

/// A cell, and the grid columns it starts at and spans.
#[derive(Clone, Copy)]
struct GridCell<'e> {
    cell: &'e Element,
    start: usize,
    span: usize,
}

/// The rows of a table, also those in content controls and custom XML.
pub(super) fn table_rows(table: &Element) -> impl Iterator<Item = &Element> {
    let mut rows = Vec::new();
    fn walk<'e>(parent: &'e Element, rows: &mut Vec<&'e Element>) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:tr" => rows.push(child),
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        walk(content, rows);
                    }
                }
                "w:customXml" | "w:sdtContent" => walk(child, rows),
                _ => {}
            }
        }
    }
    walk(table, &mut rows);
    rows.into_iter()
}

/// The cells of a row, also those in content controls and custom XML.
fn row_cells(row: &Element) -> impl Iterator<Item = &Element> {
    let mut cells = Vec::new();
    fn walk<'e>(parent: &'e Element, cells: &mut Vec<&'e Element>) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:tc" => cells.push(child),
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        walk(content, cells);
                    }
                }
                "w:customXml" | "w:sdtContent" => walk(child, cells),
                _ => {}
            }
        }
    }
    walk(row, &mut cells);
    cells.into_iter()
}

/// The cells of a table, and the marks of comments between them, in order.
fn cells_and_marks(table: &Element) -> std::vec::IntoIter<&Element> {
    fn walk<'e>(parent: &'e Element, found: &mut Vec<&'e Element>) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:tr" | "w:sdt" | "w:customXml" | "w:sdtContent" => walk(child, found),
                "w:tc" => found.push(child),
                _ if is_comment_mark(child) => found.push(child),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    walk(table, &mut found);
    found.into_iter()
}

/// Whether an element holds any text that shows.
fn has_text(element: &Element) -> bool {
    element.elements().any(|child| {
        if child.is("w:t") || child.is("w:delText") {
            !child.text().trim().is_empty()
        } else {
            has_text(child)
        }
    })
}

/// A count such as `w:gridBefore` of a row's properties.
fn grid_count(properties: Option<&Element>, name: &str) -> usize {
    properties
        .and_then(|pr| pr.child(name))
        .and_then(|count| count.attr("w:val"))
        .and_then(|count| count.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(kernova_document::MAX_TABLE_SIZE)
}

/// A length in twentieths of a point, as `w:gridCol` gives, in points.
fn parse_twips(value: &str) -> Option<f32> {
    parse_length(value, 20.0).filter(|points| points.is_finite() && *points >= 0.0)
}

/// English Metric Units, DrawingML's length, per point.
const EMU_PER_POINT: f64 = 12_700.0;

/// The largest extent DrawingML allows, 27 273 042 316 900 EMU, in points.
const MAX_EXTENT: f64 = 27_273_042_316_900.0 / EMU_PER_POINT;

fn drawing_effects(frame: &Element) -> kernova_document::photo::Effects {
    use kernova_document::photo::{Effects, Mask};
    let attr = |name, field| descendant(frame, name).and_then(|elem| elem.attr(field));
    let number = |name, field| {
        attr(name, field)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .unwrap_or(0.)
    };
    let percent = |field| (number("a:lum", field) / 1000.).round().clamp(-100., 100.) as i16;
    Effects {
        trim: ["l", "t", "r", "b"].map(|s| number("a:srcRect", s) / 100000.),
        degrees: number("a:xfrm", "rot") / 60000.,
        flip_h: matches!(attr("a:xfrm", "flipH"), Some("1" | "true")),
        flip_v: matches!(attr("a:xfrm", "flipV"), Some("1" | "true")),
        brightness: percent("bright"),
        contrast: percent("contrast"),
        mask: match attr("a:prstGeom", "prst") {
            Some("ellipse") => Mask::Ellipse,
            Some("roundRect") => Mask::RoundRect,
            Some("diamond") => Mask::Diamond,
            _ => Mask::Rectangle,
        },
        ..Default::default()
    }
}

/// Whether an `a:srcRect` cuts anything off its picture.
fn cropped(rect: &Element) -> bool {
    ["l", "t", "r", "b"].into_iter().any(|side| {
        rect.attr(side)
            .and_then(|value| value.trim().parse::<f64>().ok())
            .is_some_and(|value| value != 0.0)
    })
}

/// Whether a VML `v:imagedata` cuts anything off its picture. Its crops
/// are fractions such as `0.25`, or 65536ths written as `16384f`.
fn vml_cropped(data: &Element) -> bool {
    ["croptop", "cropbottom", "cropleft", "cropright"]
        .into_iter()
        .any(|side| {
            data.attr(side)
                .map(|value| value.trim().trim_end_matches('f'))
                .and_then(|value| value.parse::<f64>().ok())
                .is_some_and(|value| value != 0.0)
        })
}

/// The first element named `name` in `element`'s subtree, in document
/// order.
fn descendant<'e>(element: &'e Element, name: &str) -> Option<&'e Element> {
    element.elements().find_map(|child| {
        if child.is(name) {
            Some(child)
        } else {
            descendant(child, name)
        }
    })
}

/// The width and height in points a VML `style` gives, such as
/// `width:120pt;height:80pt`.
fn vml_size(style: &str) -> Option<(f64, f64)> {
    let length = |name: &str| {
        let value = style.split(';').find_map(|part| {
            let (key, value) = part.split_once(':')?;
            (key.trim() == name).then(|| value.trim())
        })?;
        let number = |unit: &str| value.strip_suffix(unit)?.trim().parse::<f64>().ok();
        number("pt")
            .or_else(|| number("in").map(|v| v * 72.0))
            .or_else(|| number("cm").map(|v| v * 72.0 / 2.54))
            .or_else(|| number("mm").map(|v| v * 72.0 / 25.4))
            .or_else(|| number("px").map(|v| v * 0.75))
    };
    Some((length("width")?, length("height")?))
}

/// The size in points of the card for something that stands beside the text.
const FLOATING_CARD: (f64, f64) = (18.0, 18.0);

/// What a drawing or an object is of.
fn what_it_is(element: &Element) -> (Card, Kept) {
    let has = |names: &[&str]| names.iter().any(|name| descendant(element, name).is_some());
    if has(&["c:chart", "cx:chart"]) {
        (Card::Chart, Kept::Charts)
    } else if has(&["dgm:relIds"]) {
        (Card::Diagram, Kept::SmartArt)
    } else if element.is("w:object") || has(&["w:object", "o:OLEObject"]) {
        (Card::Object, Kept::Objects)
    } else if element.is("w:contentPart") || has(&["w:contentPart", "w14:contentPart"]) {
        (Card::Ink, Kept::Ink)
    } else if has(&["w:txbxContent"]) {
        (Card::TextBox, Kept::TextBoxes)
    } else if has(&["wps:wsp", "wpg:wgp", "wpc:wpc"]) || !has(&["a:blip", "v:imagedata"]) {
        (Card::Shape, Kept::Shapes)
    } else {
        (Card::Picture, Kept::Pictures)
    }
}

/// Reads a part, and notes for the trace, if there is one, that what is
/// read next is in it.
pub(super) fn parse(part: &str, bytes: &[u8], trace: &mut Option<Trace>) -> Option<Element> {
    let (root, tree) = parse_placed(bytes, trace.is_some())?;
    if let Some((trace, tree)) = trace.as_mut().zip(tree) {
        trace.begin(part, tree, None);
    }
    Some(root)
}

/// Reads a part; if it is traced, its elements say where they stand, and
/// there is a tree to find them in.
pub(super) fn parse_placed(bytes: &[u8], traced: bool) -> Option<(Element, Option<Arc<Tree>>)> {
    if !traced {
        return Some((crate::xml::parse(bytes).ok()?, None));
    }
    let tree = Tree::parse(bytes, &[]).ok()?;
    Some((tree.root.to_placed_xml(), Some(Arc::new(tree))))
}

/// The branch of `mc:AlternateContent` to read: the fallback, meant for
/// programs that know none of the alternatives, or else the first choice.
fn alternate(element: &Element) -> Option<&Element> {
    element
        .child("mc:Fallback")
        .or_else(|| element.child("mc:Choice"))
}

/// Text of `w:t`: line breaks and other control characters in the XML text
/// are not breaks in Word.
fn clean_text(text: &str) -> String {
    text.chars()
        .filter_map(|ch| match ch {
            '\t' => Some('\t'),
            '\n' | '\r' => Some(' '),
            ch if ch.is_control() => None,
            ch => Some(ch),
        })
        .collect()
}

/// The text of an equation, in reading order.
fn math_text(element: &Element, out: &mut String) {
    for node in &element.children {
        if let Node::Element(child) = node {
            if child.is("m:t") || child.is("w:t") {
                out.push_str(&clean_text(&child.text()));
            } else {
                math_text(child, out);
            }
        }
    }
}

fn read_note(element: &Element, out: &mut Vec<kernova_document::scholar::NoteSpan>) {
    use kernova_document::scholar::NoteSpan;
    if element.is("w:r") {
        let props = element.child("w:rPr");
        let on = |tag| {
            props
                .and_then(|p| p.child(tag))
                .is_some_and(|v| !matches!(v.attr("w:val"), Some("none" | "0" | "false" | "off")))
        };
        for text in element.elements().filter(|e| e.is("w:t")) {
            out.push(NoteSpan {
                text: text.text(),
                bold: on("w:b"),
                italic: on("w:i"),
                underline: on("w:u"),
            });
        }
    } else {
        if element.is("w:p") && !out.is_empty() {
            out.push(NoteSpan {
                text: "\n".into(),
                ..Default::default()
            })
        }
        for child in element.elements() {
            read_note(child, out)
        }
    }
}

fn simple_math(element: &Element) -> Option<kernova_document::scholar::Content> {
    use kernova_document::scholar::Content;
    let root = element.child("m:oMath").unwrap_or(element);
    let mut parts = root.elements();
    let term = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let text = |tag| {
        let mut text = String::new();
        math_text(term.child(tag)?, &mut text);
        Some(text)
    };
    Some(match term.name.as_str() {
        "m:f" => Content::Fraction {
            top: text("m:num")?,
            bottom: text("m:den")?,
        },
        "m:sSup" => Content::Power {
            base: text("m:e")?,
            exponent: text("m:sup")?,
        },
        "m:rad"
            if term
                .child("m:deg")
                .is_none_or(|d| descendant(d, "m:t").is_none()) =>
        {
            Content::Radical(text("m:e")?)
        }
        _ => return None,
    })
}
fn citation(element: &Element) -> Option<kernova_document::scholar::Content> {
    let encoded = element
        .attr("w:instr")?
        .trim()
        .strip_prefix("CITATION K_")?;
    let mut parts = encoded.split('.');
    let mut next = || String::from_utf8(kernova_document::base64::decode(parts.next()?)?).ok();
    Some(kernova_document::scholar::Content::Reference {
        author: next()?,
        title: next()?,
        year: next()?,
    })
}

fn is_watermark_paragraph(p: &Element) -> bool {
    p.name == "w:p"
        && p.elements().count() == 1
        && p.child("w:r").is_some_and(|r| {
            r.elements().count() == 1
                && r.child("w:pict")
                    .and_then(|e| e.child("v:shape"))
                    .is_some_and(|s| {
                        s.attr("id") == Some("KernovaWatermark") && s.child("v:textpath").is_some()
                    })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_text() {
        assert_eq!(clean_text("a\nb\tc\u{1}d"), "a b\tcd");
    }
}
