//! A sheet's `sheetData`: every row and cell that is as the file has it is
//! written as the file has it.

use super::follow::Follow;
use super::strings::{Strings, escape};
use super::styles::{SameStyles, Styles};
use crate::arrays::{Marks, meant};
use crate::export::{array_range, file_value, number, spilled};
use crate::import::is_date_code;
use kernova_sheet::formula::{FileArray, offset_text, parse};
use kernova_sheet::{
    Cell, CellContent, CellRange, CellRef, Extent, MAX_ROWS, Sheet, SheetId, StyleId, Value,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// A sheet's cells as the file writes them.
#[derive(Default)]
pub(super) struct Grid<'a> {
    /// The prefix of the part's elements, with its colon.
    prefix: &'a str,
    rows: Vec<SourceRow<'a>>,
    cells: Vec<SourceCell<'a>>,
}

struct SourceRow<'a> {
    row: u32,
    /// Whether the file says which row it is; one that does not comes after
    /// the row before it.
    numbered: bool,
    raw: &'a str,
    open: &'a str,
    cells: Range<usize>,
    /// What the row holds besides cells.
    rest: String,
}

struct SourceCell<'a> {
    at: CellRef,
    /// Whether the file says where it is, as with rows.
    numbered: bool,
    /// The cell's format in the file, where it names one.
    format: Option<u32>,
    raw: &'a str,
    formula: Option<Box<SourceFormula>>,
    /// Whether its formula may spill.
    dynamic: bool,
}

impl SourceCell<'_> {
    /// Whether its formula works with arrays.
    fn is_array(&self) -> bool {
        let formula = self.formula.as_ref();
        self.dynamic || formula.is_some_and(|formula| formula.kind == Kind::Array)
    }
}

#[derive(Clone, PartialEq)]
enum Kind {
    Normal,
    /// Written for a group of cells, by its number.
    Shared(String),
    Array,
    /// A what-if table: the cell has a value, and no formula to show.
    Data,
}

#[derive(Clone)]
struct SourceFormula {
    kind: Kind,
    text: String,
    reference: Option<CellRange>,
}

/// An attribute's value as text.
fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    tag.attributes().flatten().find_map(|attr| {
        (attr.key.as_ref() == name).then(|| {
            quick_xml::escape::unescape(&attr.value)
                .map(|value| value.into_owned())
                .unwrap_or_default()
        })
    })
}

impl<'a> Grid<'a> {
    /// Reads what a `sheetData` holds.
    pub fn read(raw: &'a str, prefix: &'a str, marks: &Marks) -> Result<Grid<'a>, String> {
        let mut grid = Grid {
            prefix,
            ..Grid::default()
        };
        let mut reader = Reader::from_str(raw);
        let mut row: Option<(SourceRow<'a>, usize)> = None;
        let mut cell: Option<(SourceCell<'a>, usize)> = None;
        let mut next_row = 0u32;
        let mut next_col = 0u32;
        let mut depth = 0usize;
        // Where something in a row that is no cell starts.
        let mut other = 0usize;
        let mut formula = false;
        loop {
            let before = reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|error| error.to_string())?;
            let after = reader.buffer_position() as usize;
            let (tag, empty) = match event {
                Event::Start(tag) => (tag, false),
                Event::Empty(tag) => (tag, true),
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                    match depth {
                        0 => {
                            if let Some((mut done, start)) = row.take() {
                                done.raw = &raw[start..after];
                                done.cells.end = grid.cells.len();
                                grid.rows.push(done);
                            }
                        }
                        1 => match cell.take() {
                            Some((mut done, start)) => {
                                done.raw = &raw[start..after];
                                grid.cells.push(done);
                            }
                            None => {
                                if let Some((row, _)) = &mut row {
                                    row.rest.push_str(&raw[other..after]);
                                }
                            }
                        },
                        2 => formula = false,
                        _ => {}
                    }
                    continue;
                }
                Event::Text(text) if formula => {
                    if let Some((cell, _)) = &mut cell
                        && let Some(formula) = &mut cell.formula
                    {
                        formula.text.push_str(&text.xml10_content());
                    }
                    continue;
                }
                Event::CData(text) if formula => {
                    if let Some((cell, _)) = &mut cell
                        && let Some(formula) = &mut cell.formula
                    {
                        formula.text.push_str(&text.xml10_content());
                    }
                    continue;
                }
                Event::GeneralRef(reference) if formula => {
                    if let Some((cell, _)) = &mut cell
                        && let Some(formula) = &mut cell.formula
                    {
                        match reference.resolve_char_ref() {
                            Ok(Some(ch)) => formula.text.push(ch),
                            _ => formula.text.push_str(
                                quick_xml::escape::resolve_predefined_entity(&reference)
                                    .unwrap_or_default(),
                            ),
                        }
                    }
                    continue;
                }
                Event::Eof => break,
                _ => continue,
            };
            let local = tag.local_name();
            match (depth, local.as_ref()) {
                (0, "row") => {
                    let number = attribute(&tag, "r")
                        .and_then(|r| r.trim().parse::<u32>().ok())
                        .filter(|r| (1..=MAX_ROWS).contains(r));
                    let index = number.map_or(next_row, |r| r - 1);
                    next_row = index + 1;
                    next_col = 0;
                    let new = SourceRow {
                        row: index,
                        numbered: number.is_some(),
                        raw: &raw[before..after],
                        open: &raw[before..after],
                        cells: grid.cells.len()..grid.cells.len(),
                        rest: String::new(),
                    };
                    if empty {
                        grid.rows.push(new);
                    } else {
                        row = Some((new, before));
                    }
                }
                (1, "c") => {
                    let index = row.as_ref().map_or(0, |(row, _)| row.row);
                    let place = attribute(&tag, "r").and_then(|r| r.parse().ok());
                    let at = place.unwrap_or(CellRef::new(index, next_col));
                    next_col = at.col + 1;
                    let new = SourceCell {
                        at,
                        numbered: place.is_some(),
                        format: attribute(&tag, "s").and_then(|s| s.parse().ok()),
                        raw: &raw[before..after],
                        formula: None,
                        dynamic: marks.is_dynamic(attribute(&tag, "cm").as_deref()),
                    };
                    if empty {
                        grid.cells.push(new);
                    } else {
                        cell = Some((new, before));
                    }
                }
                (1, _) => {
                    other = before;
                    if empty && let Some((row, _)) = &mut row {
                        row.rest.push_str(&raw[before..after]);
                    }
                }
                (2, "f") => {
                    if let Some((cell, _)) = &mut cell {
                        let kind = match attribute(&tag, "t").as_deref() {
                            Some("shared") => {
                                Kind::Shared(attribute(&tag, "si").unwrap_or_default())
                            }
                            Some("array") => Kind::Array,
                            Some("dataTable") => Kind::Data,
                            _ => Kind::Normal,
                        };
                        cell.formula = Some(Box::new(SourceFormula {
                            kind,
                            text: String::new(),
                            reference: attribute(&tag, "ref").and_then(|r| r.parse().ok()),
                        }));
                        formula = !empty;
                    }
                }
                _ => {}
            }
            if !empty {
                depth += 1;
            }
        }
        // The formulas of a group are written out in its first cell only.
        let mut masters: HashMap<String, (CellRef, String)> = HashMap::new();
        for cell in &mut grid.cells {
            let Some(formula) = &mut cell.formula else {
                continue;
            };
            if let Kind::Shared(group) = &formula.kind {
                if formula.text.trim().is_empty() {
                    if let Some((at, text)) = masters.get(group) {
                        formula.text = offset_text(
                            text,
                            i64::from(cell.at.row) - i64::from(at.row),
                            i64::from(cell.at.col) - i64::from(at.col),
                        );
                    }
                } else {
                    masters.insert(group.clone(), (cell.at, formula.text.clone()));
                }
            }
        }
        Ok(grid)
    }

    /// The shared strings the cells use.
    pub fn strings(&self) -> impl Iterator<Item = usize> + '_ {
        self.cells.iter().filter_map(|cell| string_of(cell.raw))
    }
}

/// The shared string a cell shows, if it shows one.
fn string_of(raw: &str) -> Option<usize> {
    let mut reader = Reader::from_str(raw);
    let mut shared = false;
    let mut value = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => match tag.local_name().as_ref() {
                "c" => {
                    shared = attribute(&tag, "t").as_deref() == Some("s");
                    if !shared {
                        return None;
                    }
                }
                "v" => value = true,
                _ => value = false,
            },
            Event::Text(text) if shared && value => {
                return text.xml10_content().trim().parse().ok();
            }
            Event::Empty(_) | Event::End(_) => value = false,
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Every shared string that cells written as `raw` show.
pub(super) fn strings_in(raw: &str) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    let mut reader = Reader::from_str(raw);
    let (mut shared, mut value) = (false, false);
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => match tag.local_name().as_ref() {
                "c" => {
                    shared = tag
                        .attributes()
                        .flatten()
                        .any(|attr| attr.key.as_ref() == "t" && &*attr.value == "s");
                    value = false;
                }
                "v" => value = true,
                _ => value = false,
            },
            Ok(Event::Text(text)) if shared && value => {
                found.extend(text.xml10_content().trim().parse::<usize>());
            }
            Ok(Event::End(_)) => value = false,
            Ok(Event::Eof) | Err(_) => return found,
            Ok(_) => {}
        }
    }
}

impl SourceCell<'_> {
    /// The cell as it is written, at another place.
    fn placed(&self, at: CellRef) -> String {
        let open = pieces(self.raw).open;
        let place = at.to_string();
        let mut out = retag(open, &[("r", Some(&place))]);
        out.push_str(&self.raw[open.len()..]);
        out
    }
}

/// A start tag with some attributes set, or taken off for `None`; the rest
/// as they are written.
fn retag(open: &str, changes: &[(&str, Option<&str>)]) -> String {
    let empty = open.ends_with("/>");
    let mut reader = Reader::from_str(open);
    // The tag alone does not end what it starts.
    reader.config_mut().check_end_names = false;
    let tag = match reader.read_event() {
        Ok(Event::Start(tag) | Event::Empty(tag)) => tag.into_owned(),
        _ => return open.to_owned(),
    };
    let mut out = format!("<{}", tag.name().as_ref());
    let mut done = vec![false; changes.len()];
    for attr in tag.attributes().flatten() {
        let name = attr.key.as_ref();
        match changes.iter().position(|(changed, _)| *changed == name) {
            Some(index) => {
                done[index] = true;
                if let (_, Some(value)) = changes[index] {
                    out.push_str(&format!(" {name}=\"{value}\""));
                }
            }
            None => {
                let quote = if attr.value.contains('"') { '\'' } else { '"' };
                out.push_str(&format!(" {name}={quote}{}{quote}", attr.value));
            }
        }
    }
    for (index, (name, value)) in changes.iter().enumerate() {
        if let (false, Some(value)) = (done[index], value) {
            out.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    out.push_str(if empty { "/>" } else { ">" });
    out
}

/// The pieces of a cell: its start tag, and what it holds.
struct Pieces<'a> {
    open: &'a str,
    formula: Option<(&'a str, &'a str)>,
    value: Option<&'a str>,
    /// Text in the cell itself, and extensions.
    rest: &'a str,
}

fn pieces(raw: &str) -> Pieces<'_> {
    let mut reader = Reader::from_str(raw);
    let mut out = Pieces {
        open: raw,
        formula: None,
        value: None,
        rest: "",
    };
    let mut depth = 0;
    let mut start = 0;
    let mut open_end = 0;
    let mut rest: Option<Range<usize>> = None;
    loop {
        let before = reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            break;
        };
        let after = reader.buffer_position() as usize;
        let (name, empty) = match event {
            Event::Start(tag) => (tag.local_name().as_ref().to_owned(), false),
            Event::Empty(tag) => (tag.local_name().as_ref().to_owned(), true),
            Event::End(tag) => {
                depth -= 1;
                if depth == 1 {
                    let piece = &raw[start..after];
                    match tag.local_name().as_ref() {
                        "f" => out.formula = Some((&raw[start..open_end], piece)),
                        "v" => out.value = Some(piece),
                        _ => {
                            let from = rest.map_or(start, |rest| rest.start);
                            rest = Some(from..after);
                        }
                    }
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        match depth {
            0 => out.open = &raw[before..after],
            1 => {
                start = before;
                open_end = after;
                if empty {
                    let piece = &raw[before..after];
                    match name.as_str() {
                        "f" => out.formula = Some((piece, piece)),
                        "v" => out.value = Some(piece),
                        _ => {
                            let from = rest.map_or(before, |rest| rest.start);
                            rest = Some(from..after);
                        }
                    }
                }
            }
            _ => {}
        }
        if !empty {
            depth += 1;
        }
    }
    if let Some(rest) = rest {
        out.rest = &raw[rest];
    }
    out
}

/// What the cells of all the workbook's sheets need to be written.
pub(super) struct Writer<'w, 'a> {
    pub follow: &'w Follow<'a>,
    pub grids: &'w HashMap<SheetId, Grid<'w>>,
    pub styles: &'w mut Styles<'a>,
    pub strings: &'w mut Strings,
    /// The style in the source that each of the workbook's is, by its
    /// number.
    pub same_styles: &'w SameStyles,
    /// Texts a table needs in its headings, whatever the cell holds.
    pub headings: &'w HashMap<(SheetId, CellRef), String>,
    /// Whether the file counts its days from 1904.
    pub date1904: bool,
    /// Changes the text of a formula about tables' columns; `None` for one
    /// it has nothing to do with.
    pub tables: &'w dyn Fn(&str) -> Option<String>,
    /// Shared strings of cells that are not written as they were.
    pub dropped: BTreeSet<usize>,
    /// Whether a cell got or lost a formula.
    pub formulas_changed: bool,
    /// What the cells of a formula that spills say in the file, and whether
    /// one says so now that did not.
    pub mark: u32,
    pub marked: bool,
    /// What formulas of the source showed in other cells.
    pub results: HashMap<SheetId, BTreeMap<CellRef, Value>>,
}

/// A cell of the source that is somewhere on the sheet now.
#[derive(Clone, Copy)]
struct Landed<'g, 'a> {
    sheet: SheetId,
    cell: &'g SourceCell<'a>,
}

/// How the columns and rows look where there is no cell.
pub(super) struct Lines {
    /// First and last column, and the format.
    pub columns: Vec<(u32, u32, u32)>,
}

impl Lines {
    fn column(&self, col: u32) -> u32 {
        self.columns
            .iter()
            .find(|(first, last, _)| (*first..=*last).contains(&col))
            .map_or(0, |(_, _, format)| *format)
    }
}

/// Whether the sheet's cells and rows are all as the file has them.
pub(super) fn is_unchanged(
    sheet: &Sheet,
    base: &Sheet,
    follow: &Follow<'_>,
    same_styles: &SameStyles,
    headings: &HashMap<(SheetId, CellRef), String>,
    tables: &dyn Fn(&str) -> Option<String>,
) -> bool {
    !follow.touches(sheet.id())
        && sheet.props().rows == base.props().rows
        && hidden(sheet) == hidden(base)
        && sheet.cell_count() == base.cell_count()
        && !headings.keys().any(|(id, _)| *id == sheet.id())
        && !follow.redefines()
        && follow.shows_the_same(sheet.id())
        && sheet
            .cells()
            .zip(base.cells())
            .all(|((at, cell), (at2, was))| {
                at == at2
                    && same_styles.are_same(was.style, cell.style)
                    && cell.content == was.content
                    && !matches!(&cell.content, CellContent::Formula { text, .. }
                        if text.contains('[') && tables(text).is_some())
            })
}

impl<'w, 'a> Writer<'w, 'a> {
    /// The `sheetData` of a sheet, start and end tags left out. `base` is
    /// the sheet as its source has it, for one that is in it.
    pub fn write(
        &mut self,
        sheet: &Sheet,
        base: Option<&Sheet>,
        prefix: &str,
        lines: &Lines,
    ) -> String {
        let id = sheet.id();
        let grids = self.grids;
        // Where the source's cells are, those of this sheet and those that
        // came from others.
        let mut landed: BTreeMap<CellRef, Landed<'_, '_>> = BTreeMap::new();
        for (from, grid) in grids {
            let moved = self.follow.touches(*from);
            // A cell from a sheet that writes its elements another way would
            // not be one here: its value and format are written anew.
            if *from != id && (!moved || grid.prefix != prefix) {
                continue;
            }
            for cell in &grid.cells {
                let place = if moved {
                    self.follow.cell(*from, cell.at)
                } else {
                    Some((*from, cell.at))
                };
                match place {
                    Some((to, at)) if to == id => {
                        landed.insert(at, Landed { sheet: *from, cell });
                    }
                    None if *from == id => self.note_dropped(cell),
                    _ => {}
                }
            }
        }
        let own = grids.get(&id);
        let mut rows: BTreeMap<u32, &SourceRow<'_>> = BTreeMap::new();
        for row in own.into_iter().flat_map(|grid| &grid.rows) {
            if let Some(place) = self.follow.line(id, true, row.row) {
                rows.insert(place, row);
            }
        }
        let whole = self.whole_groups(id, sheet, &landed);
        let arrays = self.arrays(sheet, &landed);
        let shown = spilled(self.follow.now, sheet);

        let mut all: BTreeSet<u32> = rows.keys().copied().collect();
        all.extend(landed.keys().map(|at| at.row));
        all.extend(sheet.cells().map(|(at, _)| at.row));
        all.extend(shown.keys().map(|at| at.row));
        all.extend(sheet.props().rows.keys().copied());
        // Headings of tables, of which some have no cell yet.
        let headings: BTreeSet<CellRef> = self
            .headings
            .keys()
            .filter(|(sheet, _)| *sheet == id)
            .map(|(_, at)| *at)
            .collect();
        all.extend(headings.iter().map(|at| at.row));
        all.extend(hidden(sheet).into_iter().flatten().copied());
        let mut cells = sheet.cells().peekable();
        let mut out = String::new();
        // The row after the last one written, which one without a number
        // would be.
        let mut next = 0;
        for row in all {
            let source = rows.get(&row).copied();
            let row_format = source
                .and_then(|source| row_format(source.open))
                .unwrap_or(0);
            let mut written: Vec<Written<'_>> = Vec::new();
            // Whether every cell is as it was; those are all the row's own.
            let mut intact = source.is_some_and(|source| source.row == row);
            let mut places: BTreeSet<u32> = landed
                .range(CellRef::new(row, 0)..=CellRef::new(row, u32::MAX))
                .map(|(at, _)| at.col)
                .collect();
            let mut here: HashMap<u32, &Cell> = HashMap::new();
            while let Some((at, cell)) = cells.next_if(|(at, _)| at.row == row) {
                places.insert(at.col);
                here.insert(at.col, cell);
            }
            places.extend(
                shown
                    .range(CellRef::new(row, 0)..=CellRef::new(row, u32::MAX))
                    .map(|(at, _)| at.col),
            );
            places.extend(
                headings
                    .range(CellRef::new(row, 0)..=CellRef::new(row, u32::MAX))
                    .map(|at| at.col),
            );
            for col in places {
                let at = CellRef::new(row, col);
                let from = landed.get(&at).copied();
                let line = if row_format != 0 {
                    row_format
                } else {
                    lines.column(col)
                };
                let markup = self.cell(
                    id,
                    prefix,
                    at,
                    from,
                    here.get(&col).copied(),
                    shown.get(&at),
                    line,
                    &whole,
                    &arrays,
                );
                intact &= matches!(markup, Written::AsItWas(_));
                written.push(markup);
            }
            if let Some(source) = source {
                intact &= written.len() == source.cells.len();
            }
            let open = row_tag(prefix, row, source, sheet, base, intact);
            let placed = source.is_some_and(|source| source.numbered || row == next);
            next = row + 1;
            match (source, open) {
                (Some(source), None) if intact && placed => out.push_str(source.raw),
                (source, open) => {
                    let rest = source.map_or("", |source| source.rest.as_str());
                    let number = (row + 1).to_string();
                    let open = open.unwrap_or_else(|| {
                        source.map_or_else(String::new, |source| {
                            retag(source.open, &[("r", Some(&number))])
                        })
                    });
                    let mut markup = String::new();
                    for cell in &written {
                        match cell {
                            Written::AsItWas(cell) if cell.numbered || intact => {
                                markup.push_str(cell.raw);
                            }
                            Written::AsItWas(cell) => markup.push_str(&cell.placed(cell.at)),
                            Written::New(cell) => markup.push_str(cell),
                            Written::Nothing => {}
                        }
                    }
                    if markup.is_empty() && rest.is_empty() {
                        out.push_str(&closed(&open));
                    } else {
                        out.push_str(&opened(&open));
                        out.push_str(&markup);
                        out.push_str(rest);
                        out.push_str(&format!("</{prefix}row>"));
                    }
                }
            }
        }
        out
    }

    /// The groups of cells that share a formula of which every cell is
    /// where it was, with the formula it had.
    fn whole_groups(
        &self,
        id: SheetId,
        sheet: &Sheet,
        landed: &BTreeMap<CellRef, Landed<'_, '_>>,
    ) -> HashSet<String> {
        let Some(grid) = self.grids.get(&id) else {
            return HashSet::new();
        };
        let mut whole = HashSet::new();
        let mut broken = HashSet::new();
        for cell in &grid.cells {
            let Some(formula) = &cell.formula else {
                continue;
            };
            let Kind::Shared(group) = &formula.kind else {
                continue;
            };
            let kept = landed.get(&cell.at).is_some_and(|landed| {
                std::ptr::eq(landed.cell, cell)
                    && matches!(
                        sheet.cell(cell.at).map(|cell| &cell.content),
                        Some(CellContent::Formula { text, .. })
                            if self.same_formula(cell, &formula.text, text)
                                && !self.changes_tables(text)
                    )
            });
            if kept {
                whole.insert(group.clone());
            } else {
                broken.insert(group.clone());
            }
        }
        whole.retain(|group| !broken.contains(group));
        whole
    }

    fn changes_tables(&self, text: &str) -> bool {
        text.contains('[') && (self.tables)(text).is_some()
    }

    /// The array formulas and what-if tables on the sheet: the first cell
    /// of each, and the cells it fills now.
    fn arrays(
        &self,
        sheet: &Sheet,
        landed: &BTreeMap<CellRef, Landed<'_, '_>>,
    ) -> HashMap<CellRef, CellRange> {
        let mut arrays = HashMap::new();
        for (at, from) in landed {
            let Some(formula) = &from.cell.formula else {
                continue;
            };
            let reference = formula
                .reference
                .filter(|range| range.contains(from.cell.at));
            let range = match formula.kind {
                Kind::Array => {
                    // As many cells as in the file, if Kernova gives as many
                    // values as it did for the formula there.
                    let now = self.follow.now.file_formula(sheet.id(), *at);
                    let now = now.and_then(|formula| formula.array);
                    let base = self.follow.base_formula(from.sheet, from.cell.at);
                    let base = base.and_then(|formula| formula.array);
                    let size = |array: Option<FileArray>| array.map(|a| Extent::of(a.range));
                    let same = size(now) == size(base);
                    let as_it_was = reference
                        .filter(|range| same && range.start == from.cell.at)
                        .and_then(|range| Extent::of(range).from(*at));
                    as_it_was.or(now.map(|array| array.range))
                }
                Kind::Data => reference
                    .and_then(|range| self.follow.range(from.sheet, range))
                    .filter(|(id, range)| *id == sheet.id() && range.start == *at)
                    .map(|(_, range)| range)
                    .filter(|_| self.is_free(sheet, from.sheet, reference)),
                Kind::Normal | Kind::Shared(_) => continue,
            };
            arrays.insert(*at, range.unwrap_or(CellRange::cell(*at)));
        }
        arrays
    }

    /// Whether nothing was typed into the cells of a what-if table. If
    /// there was, it fills its first cell only, and Excel says what is in
    /// its way.
    fn is_free(&self, sheet: &Sheet, from: SheetId, range: Option<CellRange>) -> bool {
        let base = self.follow.base_sheet(from);
        range.is_none_or(|range| {
            range.iter().skip(1).all(|cell| {
                let was = base.and_then(|base| base.cell(cell)).map(|c| &c.content);
                let now = self.follow.cell(from, cell);
                let now = now.and_then(|(_, at)| sheet.cell(at)).map(|c| &c.content);
                was == now
            })
        })
    }

    /// Whether the formula text of a source's cell is what the workbook
    /// holds as `text`.
    fn same_formula(&self, cell: &SourceCell<'_>, file: &str, text: &str) -> bool {
        meant(file.trim(), cell.is_array(), self.follow.names()) == text
    }

    #[allow(clippy::too_many_arguments)]
    fn cell<'g>(
        &mut self,
        sheet: SheetId,
        prefix: &str,
        at: CellRef,
        from: Option<Landed<'g, 'g>>,
        cell: Option<&Cell>,
        shown: Option<&Value>,
        line: u32,
        whole: &HashSet<String>,
        arrays: &HashMap<CellRef, CellRange>,
    ) -> Written<'g> {
        let place = at.to_string();
        let base = from.and_then(|from| {
            self.follow
                .base_sheet(from.sheet)
                .and_then(|base| base.cell(from.cell.at))
        });
        let heading = self.headings.get(&(sheet, at)).cloned();
        let blank = Cell::default();
        // A cell that only shows what a formula in another gives.
        let is_empty = cell.is_none_or(|cell| cell.content == blank.content);
        if is_empty && heading.is_none() {
            let was = from.and_then(|from| self.result(from));
            if was.as_ref() != shown {
                return self.shows(prefix, &place, from, cell.unwrap_or(&blank), shown, line);
            }
        }
        let Some(cell) = cell.or(heading.is_some().then_some(&blank)) else {
            let Some(from) = from else {
                return Written::Nothing;
            };
            if base.is_some() {
                // Cleared, with its format; the column's is not to show.
                self.note_dropped(from.cell);
                return if line != 0 {
                    Written::New(format!("<{prefix}c r=\"{place}\"/>"))
                } else {
                    Written::Nothing
                };
            }
            // One Kernova has nothing to show for, such as an empty cell
            // that is not locked.
            if from.cell.at == at && from.sheet == sheet {
                return Written::AsItWas(from.cell);
            }
            return Written::New(from.cell.placed(at));
        };
        let source_format = from.and_then(|from| from.cell.format);
        let format = self.format(from, cell, line);
        // Days since 1900, as Kernova counts them.
        let days = self.days(cell.style);
        let format_text = (format != 0).then(|| format.to_string());

        let Some(from) = from else {
            let content = self.content(prefix, sheet, at, &cell.content, heading, days);
            return Written::New(compose(prefix, &place, format_text.as_deref(), &content));
        };
        let same_place = from.cell.at == at && from.sheet == sheet;
        let same_format = format == source_format.unwrap_or(0);
        let empty = CellContent::default();
        let was = base.map_or(&empty, |cell| &cell.content);

        let same_input = match (was, &cell.content) {
            (
                CellContent::Formula {
                    text: old, fills, ..
                },
                CellContent::Formula {
                    text, fills: now, ..
                },
            ) => {
                let known = self.formula_now(from);
                let same = if self.follow.moves_formulas() {
                    self.same_formula(from.cell, &known, text)
                } else {
                    old == text
                };
                // One that no longer finds the room to fill its cells is
                // written as one that spills, which says so.
                let is_array = from.cell.is_array();
                let marked = self.follow.now.file_formula(sheet, at);
                let marked = marked.and_then(|formula| formula.array);
                let as_marked = marked.is_none_or(|array| {
                    if is_array {
                        array.dynamic == from.cell.dynamic
                    } else {
                        !self.follow.redefines()
                    }
                });
                let same = same && fills == now && as_marked;
                let written = from
                    .cell
                    .formula
                    .as_ref()
                    .map_or("", |formula| formula.text.as_str());
                let as_written = known == written && !self.changes_tables(text);
                match (&from.cell.formula, same) {
                    (Some(formula), true) => match &formula.kind {
                        Kind::Shared(group) => {
                            if same_place && as_written && whole.contains(group) {
                                Same::AsWritten
                            } else {
                                Same::Text(known)
                            }
                        }
                        Kind::Array | Kind::Data => {
                            if as_written && arrays.get(&at) == formula.reference.as_ref() {
                                Same::AsWritten
                            } else {
                                Same::Text(known)
                            }
                        }
                        Kind::Normal => {
                            if as_written {
                                Same::AsWritten
                            } else {
                                Same::Text(known)
                            }
                        }
                    },
                    _ => Same::No,
                }
            }
            (was, now) if was == now => match &from.cell.formula {
                // A what-if table: its places move with the cells.
                Some(formula)
                    if formula.kind == Kind::Data
                        && (!same_place || self.follow.moves_formulas()) =>
                {
                    Same::Text(String::new())
                }
                _ => Same::AsWritten,
            },
            _ => Same::No,
        };
        let same_value = heading.is_none()
            && match (was, &cell.content) {
                (
                    CellContent::Formula { cached: a, .. },
                    CellContent::Formula { cached: b, .. },
                ) => a == b,
                (a, b) => a == b,
            };
        if matches!(same_input, Same::AsWritten) && same_value && same_format {
            if same_place {
                return Written::AsItWas(from.cell);
            }
            return Written::New(from.cell.placed(at));
        }
        let old = pieces(from.cell.raw);
        if heading.is_none() && !matches!(same_input, Same::No) {
            // The formula stays; its value, the format or the place changed.
            let formula = match (&same_input, old.formula, &from.cell.formula) {
                (Same::AsWritten, Some((_, whole)), _) => whole.to_owned(),
                (Same::Text(text), Some((open, _)), Some(formula)) => {
                    self.formula_markup(prefix, open, formula, text, from.sheet, at, arrays)
                }
                _ => String::new(),
            };
            let (kind, value) = if same_value {
                (None, old.value.unwrap_or_default().to_owned())
            } else {
                let (kind, value) = computed(&cell.content, days);
                self.note_dropped(from.cell);
                (Some(kind), value_markup(prefix, value))
            };
            let mut changes = vec![("r", Some(place.as_str())), ("s", format_text.as_deref())];
            if let Some(kind) = kind {
                changes.push(("t", kind));
                // What the value was, for a picture or a stock in a cell.
                changes.push(("vm", None));
            }
            let open = retag(old.open, &changes);
            let inside = format!("{formula}{value}{}", if same_value { old.rest } else { "" });
            return Written::New(if inside.is_empty() {
                closed(&open)
            } else {
                format!("{}{inside}</{prefix}c>", opened(&open))
            });
        }
        // Something else is in the cell now.
        self.note_dropped(from.cell);
        let content = self.content(prefix, sheet, at, &cell.content, heading, days);
        let changes = [
            ("r", Some(place.as_str())),
            ("s", format_text.as_deref()),
            ("t", content.kind),
            ("vm", None),
            ("cm", content.mark.as_deref()),
        ];
        let open = retag(old.open, &changes);
        Written::New(if content.markup.is_empty() {
            closed(&open)
        } else {
            format!("{}{}</{prefix}c>", opened(&open), content.markup)
        })
    }

    /// What a formula in another cell showed in a cell of the source.
    fn result(&self, from: Landed<'_, '_>) -> Option<Value> {
        self.results.get(&from.sheet)?.get(&from.cell.at).cloned()
    }

    /// Writes a cell that shows what a formula in another gives, or no
    /// longer does.
    fn shows<'g>(
        &mut self,
        prefix: &str,
        place: &str,
        from: Option<Landed<'g, 'g>>,
        cell: &Cell,
        shown: Option<&Value>,
        line: u32,
    ) -> Written<'g> {
        let format = self.format(from, cell, line);
        let format_text = (format != 0).then(|| format.to_string());
        let days = self.days(cell.style);
        let (kind, value) = match shown {
            Some(value) => dated(value, false, days),
            None => (None, None),
        };
        if value.is_none() && format == 0 && line == 0 {
            if let Some(from) = from {
                self.note_dropped(from.cell);
            }
            return Written::Nothing;
        }
        let content = Content {
            kind,
            mark: None,
            markup: value_markup(prefix, value),
        };
        let Some(from) = from else {
            return Written::New(compose(prefix, place, format_text.as_deref(), &content));
        };
        self.note_dropped(from.cell);
        let changes = [
            ("r", Some(place)),
            ("s", format_text.as_deref()),
            ("t", content.kind),
            ("vm", None),
            ("cm", None),
        ];
        let open = retag(pieces(from.cell.raw).open, &changes);
        Written::New(if content.markup.is_empty() {
            closed(&open)
        } else {
            format!("{}{}</{prefix}c>", opened(&open), content.markup)
        })
    }

    /// The format a cell has in the file.
    fn format(&mut self, from: Option<Landed<'_, '_>>, cell: &Cell, line: u32) -> u32 {
        let base = from.and_then(|from| {
            let base = self.follow.base_sheet(from.sheet)?;
            base.cell(from.cell.at)
        });
        let was = base.map_or(StyleId::DEFAULT, |cell| cell.style);
        let source_format = from.and_then(|from| from.cell.format);
        match from {
            Some(_) if self.same_styles.are_same(was, cell.style) => source_format.unwrap_or(0),
            _ if cell.style.is_default() && from.is_none() => line,
            // The cell's format held something Kernova does not show, such
            // as a cell that is not locked: that stays.
            Some(_) if base.is_none() && source_format.is_some() => self
                .styles
                .format_over(source_format.unwrap_or(0), cell.style),
            _ => self.styles.format(cell.style),
        }
    }

    /// How many days less the file counts for a date.
    fn days(&self, style: StyleId) -> f64 {
        let code = self.follow.now.style(style);
        if self.date1904 && is_date_code(code.format_code()) {
            1462.0
        } else {
            0.0
        }
    }

    /// The formula the source's cell would have now, had nobody touched it.
    fn formula_now(&self, from: Landed<'_, '_>) -> String {
        let Some(formula) = &from.cell.formula else {
            return String::new();
        };
        self.follow
            .cell_formula(&formula.text, from.sheet, from.cell.at)
    }

    #[allow(clippy::too_many_arguments)]
    fn formula_markup(
        &self,
        prefix: &str,
        open: &str,
        formula: &SourceFormula,
        text: &str,
        sheet: SheetId,
        at: CellRef,
        arrays: &HashMap<CellRef, CellRange>,
    ) -> String {
        let text = if text.contains('[') {
            (self.tables)(text).unwrap_or_else(|| text.to_owned())
        } else {
            text.to_owned()
        };
        let reference = arrays.get(&at).copied().map(array_range);
        let changes: Vec<(&str, Option<String>)> = match formula.kind {
            Kind::Normal => Vec::new(),
            Kind::Shared(_) => vec![("t", None), ("si", None), ("ref", None)],
            Kind::Array => vec![("ref", reference)],
            Kind::Data => {
                let mut changes = vec![("ref", reference)];
                // The cells the table puts its values in.
                let mut reader = Reader::from_str(open);
                reader.config_mut().check_end_names = false;
                if let Ok(Event::Start(tag) | Event::Empty(tag)) = reader.read_event() {
                    for name in ["r1", "r2"] {
                        if let Some(cell) = attribute(&tag, name) {
                            let now = self.follow.formula(&cell, sheet);
                            let lost = now.contains('#');
                            changes.push((name, Some(if lost { cell } else { now })));
                        }
                    }
                }
                changes
            }
        };
        let changes: Vec<(&str, Option<&str>)> = changes
            .iter()
            .map(|(name, value)| (*name, value.as_deref()))
            .collect();
        let open = retag(open, &changes);
        if text.is_empty() {
            closed(&open)
        } else {
            format!("{}{}</{prefix}f>", opened(&open), escape(&text))
        }
    }

    /// Notes that a cell's text is not written as it was, so that it does
    /// not stay behind in the list of the workbook's strings.
    fn note_dropped(&mut self, cell: &SourceCell<'_>) {
        if let Some(index) = string_of(cell.raw) {
            self.dropped.insert(index);
        }
        if cell.formula.is_some() {
            self.formulas_changed = true;
        }
    }

    fn content(
        &mut self,
        prefix: &str,
        sheet: SheetId,
        at: CellRef,
        content: &CellContent,
        heading: Option<String>,
        days: f64,
    ) -> Content {
        if let Some(text) = heading {
            let index = self.strings.add(&text);
            return Content {
                kind: Some("s"),
                mark: None,
                markup: format!("<{prefix}v>{index}</{prefix}v>"),
            };
        }
        match content {
            CellContent::Value(Value::Empty) => Content {
                kind: None,
                mark: None,
                markup: String::new(),
            },
            CellContent::Value(Value::Text(text)) => Content {
                kind: Some("s"),
                mark: None,
                markup: format!("<{prefix}v>{}</{prefix}v>", self.strings.add(text)),
            },
            CellContent::Value(_) => {
                let (kind, value) = computed(content, days);
                Content {
                    kind,
                    mark: None,
                    markup: value_markup(prefix, value),
                }
            }
            CellContent::Formula { text, .. } => {
                self.formulas_changed = true;
                let formula = self.follow.now.file_formula(sheet, at);
                let array = formula.as_ref().and_then(|formula| formula.array);
                let text = match formula {
                    Some(formula) if parse(text).is_ok() => formula.text,
                    _ => (self.tables)(text).unwrap_or_else(|| text.clone()),
                };
                let (kind, value) = computed(content, days);
                let open = match array {
                    Some(array) => {
                        let range = array_range(array.range);
                        format!("<{prefix}f t=\"array\" ref=\"{range}\">")
                    }
                    None => format!("<{prefix}f>"),
                };
                let dynamic = array.is_some_and(|array| array.dynamic);
                self.marked |= dynamic;
                Content {
                    kind,
                    mark: dynamic.then(|| self.mark.to_string()),
                    markup: format!(
                        "{open}{}</{prefix}f>{}",
                        escape(&text),
                        value_markup(prefix, value)
                    ),
                }
            }
        }
    }
}

enum Same {
    /// The formula as the file writes it, or no formula either way.
    AsWritten,
    /// The same formula, which has to be written as this text now.
    Text(String),
    No,
}

enum Written<'g> {
    AsItWas(&'g SourceCell<'g>),
    New(String),
    Nothing,
}

struct Content {
    kind: Option<&'static str>,
    /// The cell's `cm`.
    mark: Option<String>,
    markup: String,
}

/// The type and the value a cell shows, as the file writes them, dates less
/// `days`.
fn computed(content: &CellContent, days: f64) -> (Option<&'static str>, Option<String>) {
    match content {
        CellContent::Value(value) => dated(value, false, days),
        CellContent::Formula { cached, .. } => dated(cached, true, days),
    }
}

fn dated(value: &Value, formula: bool, days: f64) -> (Option<&'static str>, Option<String>) {
    match value {
        Value::Number(n) => file_value(&Value::Number(n - days), formula),
        other => file_value(other, formula),
    }
}

fn value_markup(prefix: &str, value: Option<String>) -> String {
    match value {
        Some(value) => format!("<{prefix}v>{}</{prefix}v>", escape(&value)),
        None => String::new(),
    }
}

fn compose(prefix: &str, place: &str, format: Option<&str>, content: &Content) -> String {
    let mut out = format!("<{prefix}c r=\"{place}\"");
    if let Some(format) = format {
        out.push_str(&format!(" s=\"{format}\""));
    }
    if let Some(kind) = content.kind {
        out.push_str(&format!(" t=\"{kind}\""));
    }
    if let Some(mark) = &content.mark {
        out.push_str(&format!(" cm=\"{mark}\""));
    }
    if content.markup.is_empty() {
        out.push_str("/>");
    } else {
        out.push_str(&format!(">{}</{prefix}c>", content.markup));
    }
    out
}

/// A start tag made one that is closed at once.
fn closed(open: &str) -> String {
    if open.ends_with("/>") {
        open.to_owned()
    } else {
        format!("{}/>", open.trim_end_matches('>').trim_end())
    }
}

/// A start tag made one that something follows.
fn opened(open: &str) -> String {
    match open.strip_suffix("/>") {
        Some(start) => format!("{}>", start.trim_end()),
        None => open.to_owned(),
    }
}

fn hidden(sheet: &Sheet) -> Option<&BTreeSet<u32>> {
    sheet
        .props()
        .filter
        .as_ref()
        .map(|filter| &filter.hidden)
        .filter(|hidden| !hidden.is_empty())
}

fn row_format(open: &str) -> Option<u32> {
    let mut reader = Reader::from_str(open);
    reader.config_mut().check_end_names = false;
    let Ok(Event::Start(tag) | Event::Empty(tag)) = reader.read_event() else {
        return None;
    };
    let custom = attribute(&tag, "customFormat")?;
    if custom != "1" && custom != "true" {
        return None;
    }
    attribute(&tag, "s")?.parse().ok()
}

/// The start tag of a row, or `None` if the source's own will do.
fn row_tag(
    prefix: &str,
    row: u32,
    source: Option<&SourceRow<'_>>,
    sheet: &Sheet,
    base: Option<&Sheet>,
    intact: bool,
) -> Option<String> {
    let height = sheet.props().rows.get(&row).copied();
    let filtered = sheet.filtered_out(row);
    let old_height = source
        .zip(base)
        .and_then(|(source, base)| base.props().rows.get(&source.row).copied());
    let was_filtered = source
        .zip(base)
        .is_some_and(|(source, base)| base.filtered_out(source.row));
    let place = (row + 1).to_string();
    let same_height = height == old_height && filtered == was_filtered;
    if let Some(source) = source
        && same_height
        && source.row == row
        && intact
    {
        return None;
    }
    let mut changes: Vec<(&str, Option<String>)> = vec![("r", Some(place))];
    if !intact {
        // Which columns the row uses, a hint Excel makes again.
        changes.push(("spans", None));
    }
    if !same_height || source.is_none() {
        let hidden = height == Some(0.0) || filtered;
        match height {
            Some(0.0) => {}
            Some(height) => {
                changes.push(("ht", Some(number(height))));
                changes.push(("customHeight", Some("1".into())));
            }
            None if old_height.is_some() => {
                changes.push(("ht", None));
                changes.push(("customHeight", None));
            }
            None => {}
        }
        changes.push(("hidden", hidden.then(|| "1".into())));
    }
    let changes: Vec<(&str, Option<&str>)> = changes
        .iter()
        .map(|(name, value)| (*name, value.as_deref()))
        .collect();
    let blank = format!("<{prefix}row>");
    Some(retag(
        source.map_or(blank.as_str(), |source| source.open),
        &changes,
    ))
}
