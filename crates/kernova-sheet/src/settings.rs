//! A sheet's settings one by one, as undo records them.
//!
//! Each says what it is about: the width of one column, one merged range,
//! the filter. Two people who set different ones both keep theirs. Those
//! that say where something is follow the cells when these move; that is
//! all in [`SheetSetting::follow`] and the functions it calls.

use crate::trail::Change;
use crate::{AutoFilter, CellRange, CellRef, PageSetup, SheetId, SheetProps};
use kernova_review::CommentId;
use kernova_theme::Color;
use std::collections::{BTreeMap, BTreeSet};

type CellComment = kernova_review::Comment<CellRef>;

/// One of a sheet's settings, with its value.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetSetting {
    /// The width of a column, `None` the default.
    ColumnWidth(u32, Option<f64>),
    /// The height of a row, `None` the default.
    RowHeight(u32, Option<f64>),
    /// Whether a range is merged.
    Merged(CellRange, bool),
    Frozen(Option<CellRef>),
    Hidden(bool),
    TabColor(Option<Color>),
    Page(Box<PageSetup>),
    GridlinesHidden(bool),
    HeadingsHidden(bool),
    Zoom(Option<u16>),
    Filter(Option<Box<AutoFilter>>),
    Highlights(Vec<crate::analysis::Highlight>),
    Visuals(Vec<crate::analysis::VisualRule>),
    Pivot(Option<crate::analysis::Pivot>),
    Tables(Vec<crate::structured::Table>),
    /// A comment on a cell or a reply, `None` where there is none.
    Comment(CommentId, Option<Box<CellComment>>),
    /// The note on a cell.
    Note(CellRef, Option<Box<crate::Note>>),
}

use SheetSetting::*;

impl SheetSetting {
    /// Whether both are about the same thing.
    pub(crate) fn is_same_setting(&self, other: &SheetSetting) -> bool {
        match (self, other) {
            (ColumnWidth(a, _), ColumnWidth(b, _)) | (RowHeight(a, _), RowHeight(b, _)) => a == b,
            (Merged(a, _), Merged(b, _)) => a == b,
            (Comment(a, _), Comment(b, _)) => a == b,
            (Note(a, _), Note(b, _)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }

    /// What this setting is of a sheet.
    pub(crate) fn of(&self, props: &SheetProps) -> SheetSetting {
        match self {
            ColumnWidth(col, _) => ColumnWidth(*col, props.columns.get(col).copied()),
            RowHeight(row, _) => RowHeight(*row, props.rows.get(row).copied()),
            Merged(range, _) => Merged(*range, props.merges.contains(range)),
            Frozen(_) => Frozen(props.frozen),
            Hidden(_) => Hidden(props.hidden),
            TabColor(_) => TabColor(props.tab_color),
            Page(_) => Page(Box::new(props.page.clone())),
            GridlinesHidden(_) => GridlinesHidden(props.gridlines_hidden),
            HeadingsHidden(_) => HeadingsHidden(props.headings_hidden),
            Zoom(_) => Zoom(props.zoom),
            Tables(_) => Tables(props.tables.clone()),
            Pivot(_) => Pivot(props.pivot),
            Visuals(_) => Visuals(props.visuals.clone()),
            Highlights(_) => Highlights(props.highlights.clone()),
            Filter(_) => Filter(props.filter.clone().map(Box::new)),
            Comment(id, _) => Comment(*id, props.comments.get(id).cloned().map(Box::new)),
            Note(at, _) => Note(*at, props.notes.get(at).cloned().map(Box::new)),
        }
    }

    pub(crate) fn put(&self, props: &mut SheetProps) {
        let put = |sizes: &mut BTreeMap<u32, f64>, index: u32, size| {
            match size {
                Some(size) => sizes.insert(index, size),
                None => sizes.remove(&index),
            };
        };
        match self {
            ColumnWidth(col, width) => put(&mut props.columns, *col, *width),
            RowHeight(row, height) => put(&mut props.rows, *row, *height),
            Merged(range, merged) => {
                props.merges.retain(|other| other != range);
                if *merged {
                    let place = props.merges.partition_point(|other| other < range);
                    props.merges.insert(place, *range);
                }
            }
            Frozen(at) => props.frozen = *at,
            Hidden(hidden) => props.hidden = *hidden,
            TabColor(color) => props.tab_color = *color,
            Page(page) => props.page = (**page).clone(),
            GridlinesHidden(hidden) => props.gridlines_hidden = *hidden,
            HeadingsHidden(hidden) => props.headings_hidden = *hidden,
            Zoom(zoom) => props.zoom = *zoom,
            Tables(tables) => props.tables = tables.clone(),
            Pivot(p) => props.pivot = *p,
            Visuals(rules) => props.visuals = rules.clone(),
            Highlights(rules) => props.highlights = rules.clone(),
            Filter(filter) => props.filter = filter.as_deref().cloned(),
            Comment(id, Some(comment)) => {
                props.comments.insert(*id, (**comment).clone());
            }
            Comment(id, None) => {
                props.comments.remove(id);
            }
            Note(at, Some(note)) => {
                props.notes.insert(*at, (**note).clone());
            }
            Note(at, None) => {
                props.notes.remove(at);
            }
        }
    }

    /// What it is once cells have moved, and on which sheet; `None` once
    /// what it was about has gone.
    pub(crate) fn follow(&self, sheet: SheetId, change: &Change) -> Option<(SheetId, Self)> {
        let here = |setting| Some((sheet, setting));
        match self {
            ColumnWidth(col, width) => here(ColumnWidth(change.line(sheet, false, *col)?, *width)),
            RowHeight(row, height) => here(RowHeight(change.line(sheet, true, *row)?, *height)),
            Merged(range, merged) => {
                let (sheet, range) = follow_merge(change, sheet, *range)?;
                Some((sheet, Merged(range, *merged)))
            }
            Comment(id, Some(comment)) => {
                let (sheet, at) = change.cell(sheet, comment.on)?;
                let mut comment = comment.clone();
                comment.on = at;
                Some((sheet, Comment(*id, Some(comment))))
            }
            Note(at, note) => {
                let (sheet, now) = change.cell(sheet, *at)?;
                let note = note.as_ref().map(|note| Box::new(note.moved(*at, now)));
                Some((sheet, Note(now, note)))
            }
            Page(page) => here(Page(Box::new(follow_page(change, sheet, page)))),
            Visuals(rules) => here(Visuals(
                rules
                    .iter()
                    .filter_map(|r| {
                        Some(crate::analysis::VisualRule {
                            range: follow_range(change, sheet, r.range)?,
                            ..*r
                        })
                    })
                    .collect(),
            )),
            Highlights(rules) => here(Highlights(
                rules
                    .iter()
                    .filter_map(|rule| {
                        Some(crate::analysis::Highlight {
                            range: follow_range(change, sheet, rule.range)?,
                            ..*rule
                        })
                    })
                    .collect(),
            )),
            Filter(Some(filter)) => {
                here(Filter(follow_filter(change, sheet, filter).map(Box::new)))
            }
            Tables(items) => here(Tables(
                items
                    .iter()
                    .filter_map(|t| {
                        let range = follow_range(change, sheet, t.range)?;
                        let mut columns = vec![String::new(); range.cols() as usize];
                        for (i, name) in t.columns.iter().enumerate() {
                            if let Some((s, after)) = change.cell(
                                sheet,
                                CellRef::new(t.range.start.row, t.range.start.col + i as u32),
                            ) && s == sheet
                                && (range.start.col..=range.end.col).contains(&after.col)
                            {
                                columns[(after.col - range.start.col) as usize] = name.clone();
                            }
                        }
                        for (n, name) in columns.iter_mut().enumerate() {
                            if name.is_empty() {
                                *name = format!("Column{}", n + 1);
                            }
                        }
                        let table = crate::structured::Table {
                            columns,
                            range,
                            ..t.clone()
                        };
                        table.valid().then_some(table)
                    })
                    .collect(),
            )),
            Pivot(Some(p)) => {
                let range = follow_range(change, p.source, p.area);
                let column = |col| {
                    change
                        .cell(p.source, CellRef::new(p.area.start.row, col))
                        .filter(|(s, _)| *s == p.source)
                        .map(|(_, a)| a.col)
                };
                let next = range.and_then(|area| {
                    Some(crate::analysis::Pivot {
                        area,
                        row: column(p.row)?,
                        value: column(p.value)?,
                        column: match p.column {
                            Some(c) => Some(column(c)?),
                            None => None,
                        },
                        ..*p
                    })
                });
                here(Pivot(next))
            }
            Pivot(None)
            | Frozen(_)
            | Hidden(_)
            | TabColor(_)
            | GridlinesHidden(_)
            | HeadingsHidden(_)
            | Zoom(_)
            | Filter(None)
            | Comment(_, None) => here(self.clone()),
        }
    }
}

/// Where a merged range went: one a cut takes only a part of, or lands on,
/// comes undone, and so does one of which a single cell is left.
pub(crate) fn follow_merge(
    change: &Change,
    sheet: SheetId,
    range: CellRange,
) -> Option<(SheetId, CellRange)> {
    match change {
        Change::Shift { .. } => {
            let (sheet, range) = change.range(sheet, range)?;
            (range.len() > 1).then_some((sheet, range))
        }
        Change::Sort {
            sheet: own,
            range: sorted,
            ..
        } => (*own != sheet || !sorted.intersects(&range)).then_some((sheet, range)),
        Change::Move {
            from, range: cut, ..
        } => {
            let whole = cut.contains(range.start) && cut.contains(range.end);
            if *from == sheet && cut.intersects(&range) {
                return if whole {
                    change.range(sheet, range)
                } else {
                    None
                };
            }
            let (landed, over) = change.landed()?;
            (landed != sheet || !over.intersects(&range)).then_some((sheet, range))
        }
    }
}

/// The ranges a page's setup and a filter are about grow and shrink with
/// rows and columns, and stay where they are when cells are cut or sorted.
fn follow_range(change: &Change, sheet: SheetId, range: CellRange) -> Option<CellRange> {
    match change {
        Change::Shift { .. } => Some(change.range(sheet, range)?.1),
        _ => Some(range),
    }
}

pub(crate) fn follow_page(change: &Change, sheet: SheetId, page: &PageSetup) -> PageSetup {
    PageSetup {
        print_area: page
            .print_area
            .and_then(|area| follow_range(change, sheet, area)),
        ..page.clone()
    }
}

pub(crate) fn follow_filter(
    change: &Change,
    sheet: SheetId,
    filter: &AutoFilter,
) -> Option<AutoFilter> {
    let columns = filter.columns.iter();
    Some(AutoFilter {
        range: follow_range(change, sheet, filter.range)?,
        columns: columns
            .filter_map(|(col, condition)| {
                Some((change.line(sheet, false, *col)?, condition.clone()))
            })
            .collect(),
        hidden: filter
            .hidden
            .iter()
            .filter_map(|row| change.line(sheet, true, *row))
            .collect(),
    })
}

impl SheetProps {
    /// The settings that differ in `new`, as they are here and there. The
    /// name is no setting: formulas go by it, so it has a step of its own.
    pub(crate) fn changes(&self, new: &SheetProps) -> Vec<(SheetSetting, SheetSetting)> {
        let SheetProps {
            name: _,
            columns,
            rows,
            merges,
            frozen,
            hidden,
            tab_color,
            page,
            gridlines_hidden,
            headings_hidden,
            zoom,
            filter,
            highlights,
            visuals,
            pivot,
            tables,
            comments,
            notes,
        } = self;
        let mut changed = Vec::new();
        // What is no longer merged comes first, to make room.
        for range in merges.iter().filter(|range| !new.merges.contains(range)) {
            changed.push(Merged(*range, false));
        }
        for range in new.merges.iter().filter(|range| !merges.contains(range)) {
            changed.push(Merged(*range, true));
        }
        let sized = |old: &BTreeMap<u32, f64>, new: &BTreeMap<u32, f64>| -> BTreeSet<u32> {
            let all = old.keys().chain(new.keys()).copied();
            all.filter(|i| old.get(i) != new.get(i)).collect()
        };
        let cols = sized(columns, &new.columns);
        changed.extend(cols.into_iter().map(|col| ColumnWidth(col, None)));
        let heights = sized(rows, &new.rows);
        changed.extend(heights.into_iter().map(|row| RowHeight(row, None)));
        let mut note = |differs: bool, setting: SheetSetting| {
            if differs {
                changed.push(setting);
            }
        };
        note(*frozen != new.frozen, Frozen(None));
        note(*hidden != new.hidden, Hidden(false));
        note(*tab_color != new.tab_color, TabColor(None));
        note(*page != new.page, Page(Box::default()));
        note(
            *gridlines_hidden != new.gridlines_hidden,
            GridlinesHidden(false),
        );
        note(
            *headings_hidden != new.headings_hidden,
            HeadingsHidden(false),
        );
        note(*zoom != new.zoom, Zoom(None));
        note(*filter != new.filter, Filter(None));
        note(*tables != new.tables, Tables(Vec::new()));
        note(*pivot != new.pivot, Pivot(None));
        note(*visuals != new.visuals, Visuals(Vec::new()));
        note(*highlights != new.highlights, Highlights(Vec::new()));
        // A reply goes before what it is to, and comes after that.
        let is_reply = |id: &CommentId, comments: &BTreeMap<CommentId, CellComment>| {
            let comment = comments.get(id);
            comment.is_some_and(|comment| comment.reply_to.is_some())
        };
        let mut gone: Vec<CommentId> = comments.keys().copied().collect();
        gone.retain(|id| !new.comments.contains_key(id));
        gone.sort_by_key(|id| !is_reply(id, comments));
        let mut there: Vec<CommentId> = new.comments.keys().copied().collect();
        there.retain(|id| comments.get(id) != new.comments.get(id));
        there.sort_by_key(|id| is_reply(id, &new.comments));
        changed.extend(gone.into_iter().chain(there).map(|id| Comment(id, None)));
        let cells = notes.keys().chain(new.notes.keys()).copied();
        let cells: BTreeSet<CellRef> = cells
            .filter(|at| notes.get(at) != new.notes.get(at))
            .collect();
        changed.extend(cells.into_iter().map(|at| Note(at, None)));
        changed
            .into_iter()
            .map(|setting| (setting.of(self), setting.of(new)))
            .collect()
    }

    /// Moves what is on the sheet with its cells. What does not come along
    /// has been taken off before.
    pub(crate) fn follow(&mut self, sheet: SheetId, change: &Change) {
        if let Change::Shift {
            sheet: own, rows, ..
        } = change
            && *own == sheet
        {
            let sizes = if *rows {
                &mut self.rows
            } else {
                &mut self.columns
            };
            *sizes = std::mem::take(sizes)
                .into_iter()
                .filter_map(|(index, size)| Some((change.line(sheet, *rows, index)?, size)))
                .collect();
            self.page = follow_page(change, sheet, &self.page);
            self.filter = (self.filter.take()).and_then(|f| follow_filter(change, sheet, &f));
            self.merges = std::mem::take(&mut self.merges)
                .into_iter()
                .filter_map(|range| Some(follow_merge(change, sheet, range)?.1))
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_tell_two_sheets_apart_and_turn_one_into_the_other() {
        let range = |text: &str| text.parse::<CellRange>().unwrap();
        let mut one = SheetProps::default();
        one.columns.insert(2, 20.0);
        one.columns.insert(3, 20.0);
        one.rows.insert(1, 30.0);
        one.merges = vec![range("A1:B2"), range("D4:E5")];
        let mut other = one.clone();
        other.columns.insert(2, 10.0);
        other.rows.clear();
        other.merges = vec![range("A1:B3"), range("D4:E5")];
        other.zoom = Some(150);
        other.filter = Some(AutoFilter::new(range("A1:C9")));
        other.frozen = Some(CellRef::new(1, 0));
        other.page.landscape = true;
        let changes = one.changes(&other);
        assert_eq!(changes.len(), 8);
        let mut made = one.clone();
        for (old, new) in &changes {
            assert_eq!(old.of(&made), *old);
            new.put(&mut made);
        }
        assert_eq!(made, other);
        for (old, _) in changes.iter().rev() {
            old.put(&mut made);
        }
        assert_eq!(made, one);
    }
}
