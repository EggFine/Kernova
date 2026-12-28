//! Saving into the file a workbook came from.
//!
//! The source is read once more, as it was, and compared with the workbook
//! as it is now. What is the same is not written: parts without a
//! difference keep their bytes, and in the others only the elements that
//! differ change. What Kernova does not know is never compared. It stays,
//! and where it is about cells it follows them: see [`follow`].

mod book;
mod cells;
mod charts;
mod check;
mod drawings;
mod follow;
mod notes;
pub(crate) mod sheet;
mod slicers;
mod strings;
mod styles;
mod tables;

use crate::arrays::{self, METADATA, METADATA_CT};
use crate::export::{MACRO_WORKBOOK_CT, SHEET_CT, WORKBOOK_CT, blank_sheet, blank_styles, spilled};
use crate::import::{Read, import};
use crate::vocab::{MAIN_NS, REL_NS};
use crate::{Exported, FileKind, XlsxError};
use book::NewSheet;
use cells::{Grid, Lines, Writer};
use drawings::Geometry;
use follow::Follow;
use kernova_ooxml::edit::Editor;
use kernova_ooxml::tree::{Elem, Item, Scope, Tree};
use kernova_sheet::{
    CellContent, CellRef, Sheet, SheetId, SheetProps, SourceFile, StyleId, Workbook,
};
use notes::Taken;
use sheet::Arrived;
use slicers::{Pivots, prune_links};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use strings::Strings;
use styles::{SameStyles, Styles};
use tables::{Outcome, Renamed};

const SST_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";
const STYLES_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
const NOTES_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
const THREADS_CT: &str = "application/vnd.ms-excel.threadedcomments+xml";
const THREADS_REL: &str =
    "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
const THREADS_NS: &str = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";
const VML_CT: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";

pub(crate) fn patch(
    now: &Workbook,
    source: &SourceFile,
    kind: Option<FileKind>,
) -> Result<Exported, XlsxError> {
    let base = import(source.bytes())?;
    let count = base.sheets.len();
    let ids: Vec<SheetId> = if source.ids().len() == count {
        source.ids().iter().map(|id| SheetId(*id)).collect()
    } else {
        (1..=count as u64).map(SheetId).collect()
    };
    let follow = Follow::new(&base, now, ids);
    let mut editor = Editor::open(source.bytes())?;
    let mut formats = HashMap::new();
    let mut headings = None;
    let convert =
        kind.is_some_and(|kind| editor.content_type(&base.main) != Some(kind.content_type()));
    if !is_same(&follow) || convert {
        let mut patch = Patch {
            editor: &mut editor,
            follow: &follow,
            base: &base,
        };
        if let Some(kind) = kind {
            patch.convert(kind)?;
        }
        let (used, tables) = patch.run(kind)?;
        formats = used;
        headings = Some(tables);
        crate::pivots::write(&mut editor, now, &base.main)?;
        crate::table_objects::write(&mut editor, now, &base.main)?;
    }
    let edited = editor.finish()?;
    let (checked, unsettled) = match headings {
        Some(headings) => {
            let checked = check::check(source.bytes(), &edited.bytes, now, &headings)?;
            (Some(checked.read), checked.unsettled)
        }
        None => (None, Vec::new()),
    };
    let cells = checked
        .as_ref()
        .map_or_else(Vec::new, |read| special_cells(now, read));
    Ok(Exported {
        bytes: edited.bytes,
        ids: now.sheets().iter().map(Sheet::id).collect(),
        formats: special_formats(now, checked.as_ref().unwrap_or(&base), &formats),
        cells,
        signature_removed: edited.signature_removed,
        unsettled,
    })
}

/// The format in the file `read` of each style of the workbook where the
/// file says more of it than Kernova shows. `found` are the formats of the
/// styles that were looked up; the others are what they were.
fn special_formats(
    now: &Workbook,
    read: &Read,
    found: &HashMap<StyleId, u32>,
) -> HashMap<StyleId, u32> {
    let is_special = |format: u32| {
        let style = read.formats.get(format as usize);
        style.is_some_and(|style| read.workbook.style(*style).file_format.is_some())
    };
    now.styles()
        .iter()
        .enumerate()
        .filter_map(|(index, style)| {
            let id = StyleId(index as u32);
            let format = found.get(&id).copied().or(style.file_format)?;
            is_special(format).then_some((id, format))
        })
        .collect()
}

/// The cells of which the file `read` says more than Kernova shows while
/// their style does not know: one that was empty and not locked before
/// something was done to it.
fn special_cells(now: &Workbook, read: &Read) -> Vec<(SheetId, CellRef, u32)> {
    let mut found = Vec::new();
    for (sheet, back) in now.sheets().iter().zip(read.workbook.sheets()) {
        for (at, cell) in back.cells() {
            if let Some(format) = read.workbook.style(cell.style).file_format
                && let Some(cell) = sheet.cell(at)
                && now.style(cell.style).file_format.is_none()
            {
                found.push((sheet.id(), at, format));
            }
        }
    }
    found
}

/// Whether nobody has changed anything. What formulas gave does not count:
/// the time of day is another one each time.
fn is_same(follow: &Follow<'_>) -> bool {
    let (base, now) = (&follow.base.workbook, follow.now);
    if !now.trail().is_empty()
        || base.meta() != now.meta()
        || !base.names().eq(now.names())
        || base.calculation() != now.calculation()
        || base.sheets().len() != now.sheets().len()
    {
        return false;
    }
    let active = base.sheet_index(base.active()).map(|i| follow.ids()[i]);
    if active != Some(now.active()) {
        return false;
    }
    let styles = SameStyles::new(base, now);
    base.sheets()
        .iter()
        .zip(follow.ids())
        .zip(now.sheets())
        .all(|((was, id), now)| {
            *id == now.id()
                && was.props() == now.props()
                && crate::chart_objects::same(Some(was), now)
                && was.cell_count() == now.cell_count()
                && was.cells().zip(now.cells()).all(|((at, a), (at2, b))| {
                    at == at2
                        && styles.are_same(a.style, b.style)
                        && match (&a.content, &b.content) {
                            (
                                CellContent::Formula { text: a, fills, .. },
                                CellContent::Formula {
                                    text: b,
                                    fills: now,
                                    ..
                                },
                            ) => a == b && fills == now,
                            (a, b) => a == b,
                        }
                })
        })
}

/// A worksheet part being changed.
struct Work {
    id: SheetId,
    part: String,
    tree: Tree,
    /// What its `sheetData` holds, taken out while the rest is worked on.
    cells: Vec<Item>,
    /// Whether the workbook still has the sheet.
    alive: bool,
}

struct Patch<'p, 'a> {
    editor: &'p mut Editor<'a>,
    follow: &'p Follow<'p>,
    base: &'p Read,
}

/// The prefix, with its colon, that elements of the main namespace have
/// where `scope` is in scope.
fn prefix(elem: &Elem) -> String {
    let markup = Elem::new(elem.scope(), "x:c").to_markup();
    let name = markup
        .trim_start_matches('<')
        .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .next()
        .unwrap_or_default();
    name.split_once(':')
        .map_or(String::new(), |(prefix, _)| format!("{prefix}:"))
}

fn raw(items: &[Item]) -> &str {
    match items {
        [Item::Other(other)] => other.as_str(),
        _ => "",
    }
}

fn root_scope() -> std::sync::Arc<Scope> {
    // The main namespace is the default one in the parts Kernova makes.
    Tree::parse(
        format!("<r xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"/>").as_bytes(),
        &[],
    )
    .expect("well formed")
    .root
    .scope()
    .clone()
}

impl Patch<'_, '_> {
    fn main(&self) -> &str {
        &self.base.main
    }

    /// The type of a relationship as this file writes it, which differs in
    /// Strict files.
    fn kind(&mut self, name: &str) -> Result<String, XlsxError> {
        let main = self.main().to_owned();
        let known = self.editor.relationships(&main)?;
        let stem = known
            .iter()
            .find_map(|rel| rel.kind.strip_suffix("/worksheet"))
            .unwrap_or(crate::vocab::REL_TYPE);
        Ok(format!("{stem}/{name}"))
    }

    fn is_strict(&mut self) -> Result<bool, XlsxError> {
        Ok(self.kind("x")?.starts_with("http://purl.oclc.org/"))
    }

    /// Markup Kernova makes for the usual kind of file, as this one wants
    /// it.
    fn dialect(&mut self, markup: String) -> Result<String, XlsxError> {
        Ok(if self.is_strict()? {
            markup
                .replace(MAIN_NS, "http://purl.oclc.org/ooxml/spreadsheetml/main")
                .replace(
                    REL_NS,
                    "http://purl.oclc.org/ooxml/officeDocument/relationships",
                )
        } else {
            markup
        })
    }

    /// Makes the file another kind: with or without macros, a workbook or
    /// a template.
    fn convert(&mut self, kind: FileKind) -> Result<(), XlsxError> {
        let main = self.main().to_owned();
        self.editor.set_content_type(&main, kind.content_type());
        if !kind.has_macros() {
            self.editor.unrelate(&main, |rel| is_macro(&rel.kind))?;
            self.editor.sweep()?;
        }
        Ok(())
    }

    fn tree(&mut self, part: &str, opaque: &[&str]) -> Result<Option<Tree>, XlsxError> {
        Ok(self.editor.tree(part, opaque)?)
    }

    /// Does all of it. Gives the formats of the workbook's styles, and the
    /// cells whose text a table decided on.
    #[allow(clippy::type_complexity)]
    fn run(
        &mut self,
        kind: Option<FileKind>,
    ) -> Result<(HashMap<StyleId, u32>, HashMap<(SheetId, CellRef), String>), XlsxError> {
        let follow = self.follow;
        let now = follow.now;
        let main = self.main().to_owned();
        let no_macros = kind.is_some_and(|kind| !kind.has_macros());

        let mut works = Vec::new();
        for (sheet, id) in self.base.sheets.iter().zip(follow.ids()) {
            let Some(mut tree) = self.tree(&sheet.part, &["x:sheetData"])? else {
                return Err(XlsxError::Invalid(format!(
                    "原文件中缺少 {}，无法存回这个文件。",
                    sheet.part
                )));
            };
            let cells = tree
                .root
                .child_mut("x:sheetData")
                .map(|data| std::mem::take(data.items_mut()))
                .unwrap_or_default();
            works.push(Work {
                id: *id,
                part: sheet.part.clone(),
                tree,
                cells,
                alive: now.sheet(*id).is_some(),
            });
        }

        let mut headings = HashMap::new();
        let mut renamed = Vec::new();
        self.tables(&mut works, &mut headings, &mut renamed)?;

        let mut new_sheets = Vec::new();
        for sheet in now.sheets() {
            if works.iter().any(|work| work.id == sheet.id()) {
                continue;
            }
            let markup = self.dialect(blank_sheet(now, sheet))?;
            let tree = Tree::parse(markup.as_bytes(), &["x:sheetData"])
                .expect("Kernova's own part is well formed");
            let part =
                self.editor
                    .add("xl/worksheets/sheet1.xml", SHEET_CT, markup.into_bytes())?;
            let kind = self.kind("worksheet")?;
            let rel = self.editor.relate(&main, &kind, &part, false)?;
            new_sheets.push(NewSheet {
                id: sheet.id(),
                rel,
            });
            works.push(Work {
                id: sheet.id(),
                part,
                tree,
                cells: Vec::new(),
                alive: true,
            });
        }

        let (formats, values_changed, formulas_changed) =
            self.cells(&mut works, &headings, &renamed)?;

        let mut arrived: BTreeMap<SheetId, Arrived> = BTreeMap::new();
        let mut notes: BTreeMap<SheetId, Vec<(CellRef, Taken)>> = BTreeMap::new();
        let mut threads: Vec<(SheetId, Elem)> = Vec::new();
        for work in &mut works {
            self.around_cells(work, &mut arrived, &mut notes, &mut threads)?;
        }
        for work in works.iter_mut().filter(|work| work.alive) {
            if let Some(arrived) = arrived.remove(&work.id) {
                sheet::arrive(&mut work.tree.root, arrived.elems);
                for (mut link, address) in arrived.links {
                    if let Some((kind, target)) = address {
                        let rel = self.editor.relate(&work.part, &kind, &target, true)?;
                        link.set_attr("r:id", rel);
                    }
                    let links = work
                        .tree
                        .root
                        .child_or_insert("x:hyperlinks", sheet::WORKSHEET);
                    let link = link.portable(links.scope());
                    links.push(link);
                }
            }
            if let Some(notes) = notes.remove(&work.id) {
                self.add_notes(work, notes)?;
            }
            let threads: Vec<&Elem> = threads
                .iter()
                .filter(|(sheet, _)| *sheet == work.id)
                .map(|(_, thread)| thread)
                .collect();
            if !threads.is_empty() {
                self.add_threads(&work.part, &threads)?;
            }
        }
        let pivots = self.pivots(&works, &new_sheets)?;
        let unnamed = self.slicers(&mut works, &pivots)?;
        self.charts()?;
        self.show_active(&mut works)?;
        for mut work in works {
            if work.alive {
                let before = follow
                    .ids()
                    .iter()
                    .position(|id| *id == work.id)
                    .and_then(|i| self.base.workbook.sheets().get(i));
                if let Some(sheet) = now.sheet(work.id)
                    && !crate::chart_objects::same(before, sheet)
                {
                    crate::chart_objects::attach(
                        self.editor,
                        now,
                        sheet,
                        &work.part,
                        &mut work.tree.root,
                    )?;
                }
                self.editor.put_tree(&work.part, &work.tree)?;
            } else {
                self.editor
                    .unrelate(&main, |rel| rel.target.eq_ignore_ascii_case(&work.part))?;
            }
        }
        self.book(
            &new_sheets,
            &unnamed,
            &renamed,
            values_changed,
            formulas_changed,
            no_macros,
        )?;
        self.properties()?;
        self.editor.sweep()?;
        Ok((formats, headings))
    }

    /// Follows the tables of every sheet, before the cells are written:
    /// their headings have a say in those.
    fn tables(
        &mut self,
        works: &mut [Work],
        headings: &mut HashMap<(SheetId, CellRef), String>,
        renamed: &mut Vec<Renamed>,
    ) -> Result<(), XlsxError> {
        let mut moved: Vec<(SheetId, String, String)> = Vec::new();
        for work in works.iter_mut() {
            let rels = self.editor.relationships(&work.part)?;
            for rel in rels.iter().filter(|rel| rel.kind.ends_with("/table")) {
                let Some(mut table) = self.tree(&rel.target, &[])? else {
                    continue;
                };
                let outcome =
                    tables::follow_table(&mut table.root, self.follow, work.id, headings, renamed);
                match outcome {
                    Outcome::Stays(sheet) => {
                        self.editor.put_tree(&rel.target, &table)?;
                        if sheet == work.id {
                            continue;
                        }
                        moved.push((sheet, rel.kind.clone(), rel.target.clone()));
                    }
                    Outcome::Gone => {}
                }
                self.editor
                    .unrelate(&work.part, |known| known.id == rel.id)?;
                if let Some(parts) = work.tree.root.child_mut("x:tableParts") {
                    parts.items_mut().retain(|item| {
                        !item
                            .as_elem()
                            .is_some_and(|part| part.attr("r:id") == Some(&rel.id))
                    });
                    recount(&mut work.tree.root, "x:tableParts");
                }
            }
        }
        for (sheet, kind, target) in moved {
            let Some(work) = works.iter_mut().find(|work| work.id == sheet) else {
                continue;
            };
            let rel = self.editor.relate(&work.part, &kind, &target, false)?;
            let parts = work
                .tree
                .root
                .child_or_insert("x:tableParts", sheet::WORKSHEET);
            let part = Elem::new(parts.scope(), "x:tablePart").with("r:id", rel);
            parts.push(part);
            recount(&mut work.tree.root, "x:tableParts");
        }
        if renamed.is_empty() {
            return Ok(());
        }
        for work in works.iter() {
            for rel in self.editor.relationships(&work.part)? {
                if rel.kind.ends_with("/table")
                    && let Some(mut table) = self.tree(&rel.target, &[])?
                    && tables::rename_in_table(&mut table.root, renamed)
                {
                    self.editor.put_tree(&rel.target, &table)?;
                }
            }
        }
        Ok(())
    }

    /// Writes the cells of every sheet, with the formats and strings they
    /// use. Gives the formats of the workbook's styles, and whether any
    /// value and any formula changed.
    #[allow(clippy::type_complexity)]
    fn cells(
        &mut self,
        works: &mut [Work],
        headings: &HashMap<(SheetId, CellRef), String>,
        renamed: &[Renamed],
    ) -> Result<(HashMap<StyleId, u32>, bool, bool), XlsxError> {
        let follow = self.follow;
        let now = follow.now;
        let main = self.main().to_owned();
        let (styles_part, styles_tree) = self.styles_part(&main)?;
        let looks: Vec<_> = self
            .base
            .formats
            .iter()
            .map(|id| self.base.workbook.style(*id).clone())
            .collect();
        let mut styles = Styles::new(styles_tree, now, self.base.has_theme, looks);
        let strings_part = self.base.strings.clone();
        let bytes = match &strings_part {
            Some(part) => self.editor.read(part)?,
            None => None,
        };
        let empty = self.dialect(format!("<sst xmlns=\"{MAIN_NS}\"/>"))?;
        let mut strings =
            Strings::read(bytes.as_deref().unwrap_or(empty.as_bytes())).map_err(|message| {
                XlsxError::Xml {
                    part: strings_part.clone().unwrap_or_default(),
                    message,
                }
            })?;
        let same_styles = SameStyles::new(&self.base.workbook, now);
        let tables = |text: &str| tables::rename_columns(text, renamed);
        let metadata_part = self.base.metadata.clone();
        let metadata = match &metadata_part {
            Some(part) => self.tree(part, &[])?,
            None => None,
        };
        let mut metadata = match metadata {
            Some(tree) => tree,
            None => {
                let markup = self.dialect(METADATA.to_owned())?;
                Tree::parse(markup.as_bytes(), &[]).expect("Kernova's own part is well formed")
            }
        };
        let mark = arrays::mark(&mut metadata);

        let prefixes: Vec<String> = works.iter().map(|work| prefix(&work.tree.root)).collect();
        let mut lines = Vec::new();
        for work in works.iter_mut() {
            let blank = SheetProps::default();
            let base = follow.base_sheet(work.id).map_or(&blank, Sheet::props);
            if let Some(sheet) = now.sheet(work.id)
                && (base.highlights != sheet.props().highlights
                    || base.visuals != sheet.props().visuals)
            {
                sheet::highlights(&mut work.tree.root, base, sheet.props(), &mut styles);
            }
            lines.push(Lines {
                columns: match now.sheet(work.id) {
                    Some(sheet) if follow.base_sheet(work.id).is_some() => sheet::update_columns(
                        &mut work.tree.root,
                        follow,
                        work.id,
                        base,
                        sheet.props(),
                    ),
                    _ => Vec::new(),
                },
            });
        }

        let mut dropped: BTreeSet<usize> = BTreeSet::new();
        let mut formulas_changed = !follow.trail().is_empty();
        let mut values_changed = formulas_changed;
        let mut done: Vec<Option<String>> = vec![None; works.len()];
        let marked;
        {
            // The cells of the sheets that have to be written again, and of
            // those that cells came from.
            let mut grids: HashMap<SheetId, Grid<'_>> = HashMap::new();
            let mut write = Vec::new();
            for (index, work) in works.iter().enumerate() {
                let unchanged = match (now.sheet(work.id), follow.base_sheet(work.id)) {
                    (Some(sheet), Some(base)) => {
                        cells::is_unchanged(sheet, base, follow, &same_styles, headings, &tables)
                    }
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                if !unchanged {
                    write.push(index);
                }
                if !unchanged || follow.touches(work.id) || !work.alive {
                    let grid = Grid::read(raw(&work.cells), &prefixes[index], &self.base.marks)
                        .map_err(|message| XlsxError::Xml {
                            part: work.part.clone(),
                            message,
                        })?;
                    if !work.alive {
                        dropped.extend(grid.strings());
                    }
                    grids.insert(work.id, grid);
                }
            }
            let results = grids
                .keys()
                .filter_map(|id| {
                    let base = follow.base_sheet(*id)?;
                    Some((*id, spilled(&self.base.workbook, base)))
                })
                .collect();
            let mut writer = Writer {
                follow,
                grids: &grids,
                styles: &mut styles,
                strings: &mut strings,
                same_styles: &same_styles,
                headings,
                tables: &tables,
                dropped,
                formulas_changed: false,
                mark,
                marked: false,
                results,
            };
            for index in write {
                values_changed = true;
                let work = &works[index];
                let sheet = now.sheet(work.id).expect("only sheets there are");
                done[index] = Some(writer.write(
                    sheet,
                    follow.base_sheet(work.id),
                    &prefixes[index],
                    &lines[index],
                ));
            }
            formulas_changed |= writer.formulas_changed;
            marked = writer.marked;
            dropped = writer.dropped;
        }
        let alive: Vec<bool> = works.iter().map(|work| work.alive).collect();
        for (work, markup) in works.iter_mut().zip(done) {
            let cells = match markup {
                Some(markup) if markup.is_empty() => Vec::new(),
                Some(markup) => vec![Item::Other(kernova_ooxml::tree::Other::new(markup))],
                None => std::mem::take(&mut work.cells),
            };
            work.cells = cells;
        }
        if !dropped.is_empty() {
            for (work, _) in works.iter().zip(alive).filter(|(_, alive)| *alive) {
                for index in cells::strings_in(raw(&work.cells)) {
                    dropped.remove(&index);
                }
            }
            strings.drop_unused(dropped);
        }
        for work in works.iter_mut() {
            let cells = std::mem::take(&mut work.cells);
            if let Some(data) = work.tree.root.child_mut("x:sheetData") {
                *data.items_mut() = cells;
            }
        }

        let formats = styles.found().clone();
        if let Some(tree) = styles.finish() {
            self.editor.put_tree(&styles_part, &tree)?;
        }
        if marked {
            match metadata_part {
                Some(part) => self.editor.put_tree(&part, &metadata)?,
                None => {
                    let bytes = metadata.write().into_bytes();
                    let part = self.editor.add("xl/metadata.xml", METADATA_CT, bytes)?;
                    let kind = self.kind("sheetMetadata")?;
                    self.editor.relate(&main, &kind, &part, false)?;
                }
            }
        }
        if let Some(bytes) = strings.finish() {
            match strings_part {
                Some(part) => self.editor.put(&part, bytes)?,
                None => {
                    let part = self.editor.add("xl/sharedStrings.xml", SST_CT, bytes)?;
                    let kind = self.kind("sharedStrings")?;
                    self.editor.relate(&main, &kind, &part, false)?;
                }
            }
        }
        Ok((formats, values_changed, formulas_changed))
    }

    fn styles_part(&mut self, main: &str) -> Result<(String, Tree), XlsxError> {
        if let Some(part) = self.base.styles.clone()
            && let Some(tree) = self.tree(&part, &[])?
            && Styles::is_usable(&tree)
        {
            return Ok((part, tree));
        }
        let markup = self.dialect(blank_styles())?;
        let tree = Tree::parse(markup.as_bytes(), &[]).expect("Kernova's own part is well formed");
        let part = match self.base.styles.clone() {
            Some(part) => {
                self.editor.put(&part, markup.into_bytes())?;
                part
            }
            None => {
                let part = self
                    .editor
                    .add("xl/styles.xml", STYLES_CT, markup.into_bytes())?;
                let kind = self.kind("styles")?;
                self.editor.relate(main, &kind, &part, false)?;
                part
            }
        };
        Ok((part, tree))
    }

    /// Everything of a sheet but its cells.
    fn around_cells(
        &mut self,
        work: &mut Work,
        arrived: &mut BTreeMap<SheetId, Arrived>,
        notes: &mut BTreeMap<SheetId, Vec<(CellRef, Taken)>>,
        threads: &mut Vec<(SheetId, Elem)>,
    ) -> Result<(), XlsxError> {
        let follow = self.follow;
        let id = work.id;
        let Some(base) = follow.base_sheet(id) else {
            return Ok(());
        };
        let moved = follow.touches(id) || follow.moves_formulas();
        let old = Geometry::new(Some(base), &work.tree.root);
        let now = follow.now.sheet(id);
        let new = Geometry::new(now, &work.tree.root);
        let rels = self.editor.relationships(&work.part)?;
        let address = |id: &str| {
            let rel = rels.iter().find(|rel| rel.id == id)?;
            rel.external.then(|| (rel.kind.clone(), rel.target.clone()))
        };
        let root = &mut work.tree.root;
        if moved {
            sheet::follow_all(root, follow, id, arrived);
            drawings::follow_controls(root, follow, id, &old, &new);
        }
        sheet::follow_links(root, follow, id, &address, arrived);
        if let Some(now) = now {
            sheet::update_props(
                root,
                follow,
                id,
                base.props(),
                now.props(),
                self.base.has_theme,
            );
            let used = follow.now.used_range(id);
            if let Some(range) = used
                && let Some(dimension) = root.child_mut("x:dimension")
                && self.base.workbook.used_range(base.id()) != used
            {
                dimension.set_attr("ref", sheet::a1(range));
            }
        }
        // Links that are gone take their addresses along.
        let mut used = BTreeSet::new();
        root.walk(&mut |elem| {
            for (name, value) in elem.attrs() {
                if name.starts_with("r:") {
                    used.insert(value.to_owned());
                }
            }
        });
        self.editor.unrelate(&work.part, |rel| {
            (rel.kind.ends_with("/hyperlink") || rel.kind.ends_with("/printerSettings"))
                && !used.contains(&rel.id)
        })?;

        let resized = now.is_some_and(|now| {
            now.props().rows != base.props().rows
                || now.props().columns != base.props().columns
                || now.props().filter.as_ref().map(|f| &f.hidden)
                    != base.props().filter.as_ref().map(|f| &f.hidden)
        });
        if !moved && !resized {
            return Ok(());
        }
        let mut taken = Vec::new();
        for rel in rels.iter().filter(|rel| !rel.external) {
            let kind = rel.kind.rsplit('/').next().unwrap_or_default();
            match kind {
                "comments" => {
                    let Some(mut tree) = self.tree(&rel.target, &[])? else {
                        continue;
                    };
                    taken = notes::follow_notes(&mut tree.root, follow, id);
                    let left = tree
                        .root
                        .child("x:commentList")
                        .is_some_and(|list| list.elements().next().is_some());
                    if left {
                        self.editor.put_tree(&rel.target, &tree)?;
                    } else {
                        self.editor
                            .unrelate(&work.part, |known| known.id == rel.id)?;
                    }
                }
                "threadedComment" | "tableSingleCells" => {
                    let Some(mut tree) = self.tree(&rel.target, &[])? else {
                        continue;
                    };
                    if kind == "threadedComment" {
                        threads.extend(notes::follow_cells(
                            &mut tree.root,
                            "x18tc:threadedComment",
                            "ref",
                            follow,
                            id,
                        ));
                    } else {
                        notes::follow_cells(&mut tree.root, "x:singleXmlCell", "r", follow, id);
                    }
                    if tree.root.elements().next().is_some() {
                        self.editor.put_tree(&rel.target, &tree)?;
                    } else {
                        self.editor
                            .unrelate(&work.part, |known| known.id == rel.id)?;
                    }
                }
                "drawing" => {
                    if let Some(mut tree) = self.tree(&rel.target, &[])? {
                        drawings::follow_drawing(&mut tree.root, follow, id, &old, &new);
                        self.editor.put_tree(&rel.target, &tree)?;
                    }
                }
                "ctrlProp" => {
                    if let Some(mut tree) = self.tree(&rel.target, &[])? {
                        for name in ["fmlaLink", "fmlaRange", "fmlaGroup", "fmlaTxbx"] {
                            drawings::follow_attribute(&mut tree.root, name, follow, id);
                        }
                        self.editor.put_tree(&rel.target, &tree)?;
                    }
                }
                _ => {}
            }
        }
        // The boxes, once it is known which notes went elsewhere.
        for rel in rels.iter().filter(|rel| rel.kind.ends_with("/vmlDrawing")) {
            let Some(bytes) = self.editor.read(&rel.target)? else {
                continue;
            };
            let text = kernova_ooxml::xml::decode(&bytes);
            let after = notes::follow_vml(&text, follow, id, &old, &new, &mut taken);
            if after == *text {
                continue;
            }
            if notes::has_shapes(&after) || !notes::has_shapes(&text) {
                self.editor.put(&rel.target, after.into_bytes())?;
            } else {
                self.editor
                    .unrelate(&work.part, |known| known.id == rel.id)?;
                let root = &mut work.tree.root;
                if root
                    .child("x:legacyDrawing")
                    .is_some_and(|e| e.attr("r:id") == Some(&rel.id))
                {
                    root.remove("x:legacyDrawing");
                }
            }
        }
        for (sheet, was, note) in taken {
            let at = note
                .note
                .attr("ref")
                .and_then(|at| at.parse().ok())
                .unwrap_or(was);
            notes.entry(sheet).or_default().push((at, note));
        }
        Ok(())
    }

    /// Puts notes that a cut brought along on a sheet.
    fn add_notes(
        &mut self,
        work: &mut Work,
        notes: Vec<(CellRef, Taken)>,
    ) -> Result<(), XlsxError> {
        let rels = self.editor.relationships(&work.part)?;
        let find = |kind: &str| {
            rels.iter()
                .find(|rel| rel.kind.ends_with(kind))
                .map(|rel| rel.target.clone())
        };
        let comments = match find("/comments") {
            Some(part) => part,
            None => {
                let markup = self.dialect(format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                     <comments xmlns=\"{MAIN_NS}\"><authors/><commentList/></comments>"
                ))?;
                let part = self
                    .editor
                    .add("xl/comments1.xml", NOTES_CT, markup.into_bytes())?;
                let kind = self.kind("comments")?;
                self.editor.relate(&work.part, &kind, &part, false)?;
                part
            }
        };
        let legacy = work
            .tree
            .root
            .child("x:legacyDrawing")
            .and_then(|elem| elem.attr("r:id"))
            .and_then(|id| rels.iter().find(|rel| rel.id == id))
            .map(|rel| rel.target.clone());
        let vml = match legacy {
            Some(part) => part,
            None => {
                let block = self
                    .follow
                    .now
                    .sheet_index(work.id)
                    .map_or(1, |index| index as u32 + 1)
                    + self.base.sheets.len() as u32;
                let part = self.editor.add(
                    "xl/drawings/vmlDrawing1.vml",
                    VML_CT,
                    notes::empty_vml(block).into_bytes(),
                )?;
                let kind = self.kind("vmlDrawing")?;
                let rel = self.editor.relate(&work.part, &kind, &part, false)?;
                let elem = Elem::new(work.tree.root.scope(), "x:legacyDrawing").with("r:id", rel);
                work.tree.root.insert_ordered(elem, sheet::WORKSHEET);
                part
            }
        };
        let mut tree = self
            .tree(&comments, &[])?
            .unwrap_or_else(|| Tree::new(Elem::new(&root_scope(), "x:comments")));
        let mut text = self
            .editor
            .read(&vml)?
            .map(|bytes| kernova_ooxml::xml::decode(&bytes).into_owned())
            .unwrap_or_default();
        for (at, note) in &notes {
            notes::add_note(&mut tree.root, note);
            let shape = note.shape.clone().unwrap_or_else(|| notes::new_shape(*at));
            text = notes::add_shape(&text, &shape, notes::next_number(&text));
        }
        self.editor.put_tree(&comments, &tree)?;
        self.editor.put(&vml, text.into_bytes())?;
        Ok(())
    }

    /// Puts the threads that a cut brought along on a sheet. Each also has
    /// a note, for programs that do not know threads.
    fn add_threads(&mut self, sheet: &str, threads: &[&Elem]) -> Result<(), XlsxError> {
        let part = match self.editor.related(sheet, "/threadedComment")? {
            Some(part) => part,
            None => {
                let markup = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                     <ThreadedComments xmlns=\"{THREADS_NS}\"/>"
                );
                let part = self.editor.add(
                    "xl/threadedComments/threadedComment1.xml",
                    THREADS_CT,
                    markup.into_bytes(),
                )?;
                self.editor.relate(sheet, THREADS_REL, &part, false)?;
                part
            }
        };
        if let Some(mut tree) = self.tree(&part, &[])? {
            for thread in threads {
                let thread = thread.portable(tree.root.scope());
                tree.root.push(thread);
            }
            self.editor.put_tree(&part, &tree)?;
        }
        Ok(())
    }

    /// Pivot tables: where they are, and the cells they are made from.
    /// Gives where each is now.
    fn pivots(&mut self, works: &[Work], new: &[NewSheet]) -> Result<Pivots, XlsxError> {
        let follow = self.follow;
        let mut places = Pivots::new();
        if !follow.moves_formulas() && works.iter().all(|work| work.alive) {
            return Ok(places);
        }
        let main = self.main().to_owned();
        let numbers = self
            .tree(&main, &[])?
            .and_then(|tree| Some(book::numbers(tree.root.child("x:sheets")?, follow, new)))
            .unwrap_or_default();
        let number = |sheet: SheetId| numbers.get(&sheet).map(u32::to_string);
        let mut used_before: BTreeSet<String> = BTreeSet::new();
        let mut used_after: BTreeSet<String> = BTreeSet::new();
        let mut refresh: BTreeSet<String> = BTreeSet::new();
        for work in works {
            for rel in self.editor.relationships(&work.part)? {
                if !rel.kind.ends_with("/pivotTable") {
                    continue;
                }
                let cache = self
                    .editor
                    .related(&rel.target, "/pivotCacheDefinition")?
                    .map(|part| part.to_ascii_lowercase());
                used_before.extend(cache.clone());
                let Some(mut tree) = self.tree(&rel.target, &[])? else {
                    continue;
                };
                let location = tree
                    .root
                    .child("x:location")
                    .and_then(|location| location.attr("ref"))
                    .and_then(|range| range.parse::<kernova_sheet::CellRange>().ok());
                let place = location.map(|range| (range, follow.range(work.id, range)));
                if let (Some(tab), Some(name)) = (number(work.id), tree.root.attr("name")) {
                    let now = match &place {
                        Some((_, now)) => now.and_then(|(sheet, _)| number(sheet)),
                        None => work.alive.then(|| tab.clone()),
                    };
                    places.insert((tab, name.to_owned()), now);
                }
                match place {
                    Some((_, None)) => {
                        self.editor
                            .unrelate(&work.part, |known| known.id == rel.id)?;
                        continue;
                    }
                    Some((was, Some((sheet, now)))) if (work.id, was) != (sheet, now) => {
                        // What a pivot table shows has as many rows and
                        // columns as it always has. Rows put into it are
                        // written over when Excel makes it again.
                        let mut range = now;
                        range.end = CellRef::new(
                            now.start.row + was.rows() - 1,
                            now.start.col + was.cols() - 1,
                        );
                        if range != now {
                            refresh.extend(cache.clone());
                        }
                        if let Some(location) = tree.root.child_mut("x:location") {
                            location.set_attr("ref", sheet::a1(range));
                        }
                        self.editor.put_tree(&rel.target, &tree)?;
                        if sheet != work.id
                            && let Some(other) = works.iter().find(|other| other.id == sheet)
                        {
                            self.editor
                                .unrelate(&work.part, |known| known.id == rel.id)?;
                            self.editor
                                .relate(&other.part, &rel.kind, &rel.target, false)?;
                        }
                    }
                    _ => {}
                }
                used_after.extend(cache);
            }
        }
        for rel in self.editor.relationships(&main)? {
            if !rel.kind.ends_with("/pivotCacheDefinition") {
                continue;
            }
            let key = rel.target.to_ascii_lowercase();
            if used_before.contains(&key) && !used_after.contains(&key) {
                // It holds a copy of the data of a table that is gone.
                self.editor.unrelate(&main, |known| known.id == rel.id)?;
                continue;
            }
            let Some(mut tree) = self.tree(&rel.target, &[])? else {
                continue;
            };
            let own = follow.ids().first().copied().unwrap_or(follow.now.active());
            if let Some(source) = tree.root.child_mut("x:cacheSource") {
                source.walk_mut(&mut |elem| {
                    if matches!(elem.name(), "x:worksheetSource" | "x:rangeSet") {
                        sheet::follow_named_range(elem, follow, own);
                    }
                });
            }
            if refresh.contains(&key) {
                tree.root.set_attr("refreshOnLoad", "1");
            }
            self.editor.put_tree(&rel.target, &tree)?;
        }
        Ok(places)
    }

    /// The charts of every sheet, chart sheets included.
    fn charts(&mut self) -> Result<(), XlsxError> {
        let main = self.main().to_owned();
        let mut open: Vec<(SheetId, String)> = Vec::new();
        for rel in self.editor.relationships(&main)? {
            let own = self
                .base
                .sheets
                .iter()
                .zip(self.follow.ids())
                .find(|(sheet, _)| sheet.part.eq_ignore_ascii_case(&rel.target))
                .map(|(_, id)| *id);
            if own.is_none() && !rel.kind.ends_with("sheet") {
                continue;
            }
            let own = own
                .or(self.follow.ids().first().copied())
                .unwrap_or(self.follow.now.active());
            for drawing in self.editor.relationships(&rel.target)? {
                if drawing.kind.ends_with("/drawing") && !drawing.external {
                    open.push((own, drawing.target));
                }
            }
        }
        let mut seen = BTreeSet::new();
        for (own, drawing) in open {
            if !seen.insert(drawing.to_ascii_lowercase()) {
                continue;
            }
            for rel in self.editor.relationships(&drawing)? {
                let chart = rel.kind.ends_with("/chart") || rel.kind.ends_with("/chartEx");
                if !chart || rel.external || !seen.insert(rel.target.to_ascii_lowercase()) {
                    continue;
                }
                if let Some(mut tree) = self.tree(&rel.target, &[])? {
                    charts::follow_chart(&mut tree.root, self.follow, own);
                    // Text boxes drawn on the chart itself.
                    for shapes in self.editor.relationships(&rel.target)? {
                        if shapes.kind.ends_with("/chartUserShapes")
                            && let Some(mut tree) = self.tree(&shapes.target, &[])?
                        {
                            drawings::follow_text_links(&mut tree.root, self.follow, own);
                            self.editor.put_tree(&shapes.target, &tree)?;
                        }
                    }
                    self.editor.put_tree(&rel.target, &tree)?;
                }
            }
        }
        Ok(())
    }

    /// Which sheet is in front: only one is, or Excel would change several
    /// at once.
    fn show_active(&mut self, works: &mut [Work]) -> Result<(), XlsxError> {
        let base = &self.base.workbook;
        let was = base
            .sheet_index(base.active())
            .and_then(|index| self.follow.ids().get(index).copied());
        let active = self.follow.now.active();
        if was == Some(active) {
            return Ok(());
        }
        for work in works.iter_mut().filter(|work| work.alive) {
            let on = work.id == active;
            if on || work.tree.root.child("x:sheetViews").is_some() {
                sheet::view(&mut work.tree.root).put_attr("tabSelected", on.then_some("1"));
            }
        }
        let main = self.main().to_owned();
        for rel in self.editor.relationships(&main)? {
            if !rel.kind.ends_with("/chartsheet") {
                continue;
            }
            if let Some(mut tree) = self.tree(&rel.target, &[])? {
                tree.root.walk_mut(&mut |elem| {
                    if elem.is("x:sheetView") {
                        elem.remove_attr("tabSelected");
                    }
                });
                self.editor.put_tree(&rel.target, &tree)?;
            }
        }
        Ok(())
    }

    fn book(
        &mut self,
        new: &[NewSheet],
        unnamed: &BTreeSet<String>,
        renamed: &[Renamed],
        values_changed: bool,
        formulas_changed: bool,
        no_macros: bool,
    ) -> Result<(), XlsxError> {
        let main = self.main().to_owned();
        let follow = self.follow;
        let Some(mut tree) = self.tree(&main, &[])? else {
            return Ok(());
        };
        let rels = self.editor.relationships(&main)?;
        let gone = |elem: &Elem| {
            elem.attr("r:id")
                .is_none_or(|id| !rels.iter().any(|rel| rel.id == id))
        };
        let root = &mut tree.root;
        let places = book::update_sheets(root, follow, new, &gone);
        book::update_views(root, follow, &places);
        let on = |value: Option<&str>| matches!(value, Some("1" | "true"));
        book::update_names(root, follow, &places, &|defined| {
            let is_macro = on(defined.attr("vbProcedure")) || on(defined.attr("xlm"));
            no_macros && is_macro
                || defined
                    .attr("name")
                    .is_some_and(|name| unnamed.contains(&name.to_uppercase()))
        });
        if let Some(names) = root.child_mut("x:definedNames") {
            for name in names.elements_mut() {
                if let Some(text) = tables::rename_columns(&name.text(), renamed) {
                    name.set_text(&text);
                }
            }
        }
        book::update_extensions(root, follow);
        prune_links(root, &|id| !rels.iter().any(|rel| rel.id == id));
        if let Some(caches) = root.child_mut("x:pivotCaches") {
            caches
                .items_mut()
                .retain(|item| !item.as_elem().is_some_and(&gone));
            if caches.elements().next().is_none() {
                root.remove("x:pivotCaches");
            }
        }
        let options = (follow.base.workbook.calculation(), follow.now.calculation());
        book::update_calculation(root, options.0, options.1, values_changed);
        self.editor.put_tree(&main, &tree)?;
        let sheets_changed = !new.is_empty()
            || places
                .tabs
                .iter()
                .enumerate()
                .any(|(from, to)| *to != Some(from));
        if formulas_changed || sheets_changed {
            // The order Excel last calculated in: it makes another.
            self.editor
                .unrelate(&main, |rel| rel.kind.ends_with("/calcChain"))?;
        }
        Ok(())
    }

    fn properties(&mut self) -> Result<(), XlsxError> {
        let follow = self.follow;
        let (was, now) = (self.base.workbook.meta(), follow.now.meta());
        self.editor
            .set_core_properties(&book::changed_properties(was, now))?;
        if let Some(part) = self.editor.related("", "/extended-properties")?
            && let Some(mut tree) = self.tree(&part, &[])?
        {
            book::update_titles(&mut tree.root, follow);
            self.editor.put_tree(&part, &tree)?;
        }
        // A picture of how the first sheet looked.
        self.editor
            .unrelate("", |rel| rel.kind.ends_with("/metadata/thumbnail"))?;
        Ok(())
    }
}

fn recount(root: &mut Elem, list: &str) {
    let Some(elem) = root.child_mut(list) else {
        return;
    };
    let count = elem.elements().count();
    if count == 0 {
        root.remove(list);
    } else {
        elem.set_attr("count", count.to_string());
    }
}

/// Whether a relationship of the workbook is to its macros.
pub(crate) fn is_macro(kind: &str) -> bool {
    let name = kind.rsplit('/').next().unwrap_or_default();
    matches!(
        name,
        "vbaProject" | "xlMacrosheet" | "xlIntlMacrosheet" | "wordVbaData" | "attachedToolbars"
    )
}

impl FileKind {
    pub(crate) fn content_type(self) -> &'static str {
        match self {
            FileKind::Workbook => WORKBOOK_CT,
            FileKind::MacroWorkbook => MACRO_WORKBOOK_CT,
        }
    }

    pub(crate) fn has_macros(self) -> bool {
        self == FileKind::MacroWorkbook
    }
}
