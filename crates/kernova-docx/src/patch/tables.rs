//! Tables: their rows, columns and cells.

use super::arrange::{Node, arrange, end_with_paragraph, last_paragraph};
use super::atoms::is_head;
use super::base::{BaseTable, BaseText};
use super::props::{SIDES, edit_elem, made, order_in};
use super::weave::start;
use super::{Cells, NewText, Patch};
use crate::DocxError;
use crate::export::{write_table_borders, write_table_props};
use crate::import::trace::CellTrace;
use crate::units::unsigned_twips;
use kernova_document::{AreaGrid, LineId, TableDef, TableId, TableRow};
use kernova_ooxml::tree::{Elem, Item};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A cell as the file has it, or as it is to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Down {
    /// It is in one row.
    Alone,
    /// The first of several rows.
    First,
    /// It goes on from the row above.
    Rest,
}

/// The table of the file that one goes on from.
struct Origin<'b, 't> {
    table: &'b BaseTable<'t>,
    /// What it was, with the numbers that rows and columns have now.
    was: TableDef,
    /// Whether it is a copy.
    is_second: bool,
}

impl<'p, 't> Patch<'p, 't> {
    /// A table as it is now.
    pub(super) fn table(
        &mut self,
        text: &BaseText<'_>,
        id: TableId,
        cells: &Cells,
        new: &mut NewText<'_>,
    ) -> Result<Node, DocxError> {
        let Some(now) = self.now.table(id) else {
            // The document sees to it that there is none like this.
            return Ok(Node {
                was: None,
                elem: Elem::new(text.scope(), "w:tbl"),
                is_same: false,
            });
        };
        let known = text.table(id);
        if let Some(table) = known.filter(|table| is_same(text, table, now, cells, new)) {
            for n in cells.values().flatten() {
                new.woven[*n] = None;
            }
            return Ok(Node {
                was: Some(start(table.elem)),
                elem: table.elem.clone(),
                is_same: true,
            });
        }
        let origin = match known {
            Some(table) => Some(Origin {
                table,
                was: table.def.clone(),
                is_second: false,
            }),
            None => copied(text, now, cells, new),
        };
        let mut elem = match &origin {
            Some(origin) => origin.table.elem.clone(),
            None => {
                let props = made(text.scope(), "w:tblPr", |w| write_table_props(w, now));
                let grid = Elem::new(text.scope(), "w:tblGrid");
                Elem::new(text.scope(), "w:tbl")
                    .holding(props)
                    .holding(grid)
            }
        };
        let was = origin.as_ref().map(|origin| &origin.was);
        table_props(&mut elem, was, now);

        let grid = now.area_grid();
        let old_grid = was.map(TableDef::area_grid);
        let mut nodes = Vec::with_capacity(now.rows.len());
        let mut above: Option<Elem> = None;
        // A row that is new above all others looks like the first that is
        // not.
        let first = (now.rows.iter()).find_map(|row| {
            let origin = origin.as_ref()?;
            row_of(origin, row.id)
        });
        for index in 0..now.rows.len() {
            let row = Row {
                text,
                now,
                grid: &grid,
                index,
                old_grid: old_grid.as_ref(),
            };
            let node = row.write(origin.as_ref(), above.as_ref().or(first), cells, new);
            above = Some(node.elem.clone());
            nodes.push(node);
        }
        let rows: HashSet<usize> = (origin.iter())
            .flat_map(|origin| origin.table.trace.rows.iter().map(|row| row.place.start))
            .collect();
        let items = arrange(&elem, &|place| rows.contains(&place), nodes);
        refill(&mut elem, items);
        Ok(Node {
            was: known.map(|table| start(table.elem)),
            elem,
            is_same: false,
        })
    }
}

/// Puts in what an element holds, behind what says how it is itself.
fn refill(elem: &mut Elem, items: Vec<Item>) {
    elem.items_mut()
        .retain(|item| item.as_elem().is_some_and(|elem| is_head(elem.name())));
    elem.items_mut().extend(items);
}

/// Whether nothing in a table of the file has changed.
fn is_same(
    text: &BaseText<'_>,
    table: &BaseTable<'_>,
    now: &TableDef,
    cells: &Cells,
    new: &NewText<'_>,
) -> bool {
    if table.def != *now {
        return false;
    }
    let mut places: Vec<usize> = cells.values().flatten().copied().collect();
    places.sort_unstable();
    let was = text.in_table(table.id);
    was.len() == places.len()
        && was.iter().zip(places).all(|(b, n)| {
            let is_same = |woven: &super::Woven| woven.is_same && woven.was == Some(*b);
            new.woven[n].as_ref().is_some_and(is_same)
                && text.paragraphs[*b].paragraph.cell == new.paragraphs[n].1.cell
        })
}

/// The table of the file that a new one is a copy of: the one most of its
/// text comes from, if it has as many rows and columns.
fn copied<'b, 't>(
    text: &'b BaseText<'t>,
    now: &TableDef,
    cells: &Cells,
    new: &NewText<'_>,
) -> Option<Origin<'b, 't>> {
    let mut votes: HashMap<TableId, usize> = HashMap::new();
    let mut count = 0;
    for n in cells.values().flatten() {
        if new.paragraphs[*n].1.is_empty() {
            continue;
        }
        count += 1;
        let like = new.woven[*n].as_ref().and_then(|woven| woven.like);
        if let Some(cell) = like.and_then(|b| text.paragraphs[b].paragraph.cell) {
            *votes.entry(cell.table).or_default() += 1;
        }
    }
    let (id, votes) = votes.into_iter().max_by_key(|(id, votes)| (*votes, id.0))?;
    let table = text.table(id)?;
    let has_same_size =
        table.def.rows.len() == now.rows.len() && table.def.columns.len() == now.columns.len();
    if votes * 2 < count || !has_same_size {
        return None;
    }
    let mut was = table.def.clone();
    let rows: HashMap<LineId, LineId> = (was.rows.iter().zip(&now.rows))
        .map(|(was, now)| (was.id, now.id))
        .collect();
    let columns: HashMap<LineId, LineId> = (was.columns.iter().zip(&now.columns))
        .map(|(was, now)| (was.id, now.id))
        .collect();
    for merge in &mut was.merges {
        merge.row = rows[&merge.row];
        merge.column = columns[&merge.column];
    }
    was.rows.iter_mut().for_each(|row| row.id = rows[&row.id]);
    (was.columns.iter_mut()).for_each(|column| column.id = columns[&column.id]);
    Some(Origin {
        table,
        was,
        is_second: true,
    })
}

/// The element of the file for a row.
fn row_of<'b>(origin: &Origin<'b, '_>, id: LineId) -> Option<&'b Elem> {
    let index = origin.was.row_index(id)?;
    let trace = origin.table.trace.rows.get(index)?;
    origin.table.inside.get(&trace.place.start).copied()
}

fn width_of(table: &TableDef, columns: Range<usize>) -> i64 {
    let width: f32 = (table.columns.get(columns).unwrap_or_default().iter())
        .map(|column| column.width)
        .sum();
    unsigned_twips(width).max(1)
}

/// Changes what a table says of itself, and its grid.
fn table_props(elem: &mut Elem, was: Option<&TableDef>, now: &TableDef) {
    let scope = elem.scope().clone();
    if let Some(was) = was {
        if was.borders != now.borders {
            let props = elem.child_or_insert("w:tblPr", &["w:tblPr", "w:tblGrid"]);
            let borders = made(&scope, "w:tblBorders", |w| {
                write_table_borders(w, now.borders)
            });
            props.put(borders, order_in("w:tblPr"));
        }
        let (old, new) = (
            width_of(was, 0..was.columns.len()),
            width_of(now, 0..now.columns.len()),
        );
        let width = elem.at_mut(&["w:tblPr", "w:tblW"]);
        if let Some(width) = width.filter(|width| old != new && width.attr("w:type") == Some("dxa"))
        {
            width.set_attr("w:w", new.to_string());
        }
        if was.columns == now.columns {
            return;
        }
    }
    let grid = elem.child_or_insert("w:tblGrid", &["w:tblPr", "w:tblGrid", "w:tr"]);
    let mut old: Vec<Option<Elem>> = (grid.children_named("w:gridCol").cloned())
        .map(Some)
        .collect();
    let place = grid.items().iter().position(|item| item.is("w:gridCol"));
    grid.remove("w:gridCol");
    let columns = now.columns.iter().map(|column| {
        let twips = unsigned_twips(column.width).max(1);
        let index = was.and_then(|was| was.column_index(column.id));
        let is_same = index
            .zip(was)
            .is_some_and(|(index, was)| unsigned_twips(was.columns[index].width).max(1) == twips);
        let own = index.and_then(|index| old.get_mut(index)?.take());
        match own {
            Some(own) if is_same => own,
            own => {
                let mut elem = own.unwrap_or_else(|| Elem::new(&scope, "w:gridCol"));
                elem.set_attr("w:w", twips.to_string());
                elem
            }
        }
    });
    let columns: Vec<Item> = columns.map(Item::from).collect();
    let place = place.unwrap_or(0);
    grid.items_mut().splice(place..place, columns);
}

/// A row being written.
struct Row<'r, 't> {
    text: &'r BaseText<'t>,
    now: &'r TableDef,
    grid: &'r AreaGrid,
    index: usize,
    old_grid: Option<&'r AreaGrid>,
}

/// A place in the row: the columns it takes, and what goes there.
struct Slot<'r> {
    columns: Range<usize>,
    down: Down,
    /// The cell of the file it is, if it is one, and the columns that had.
    was: Option<(&'r CellTrace, Range<usize>)>,
    /// Whether the row has nothing there, as it had nothing.
    is_hole: bool,
}

impl<'r, 't> Row<'r, 't> {
    fn write(
        &self,
        origin: Option<&Origin<'r, 't>>,
        near: Option<&Elem>,
        cells: &Cells,
        new: &mut NewText<'_>,
    ) -> Node {
        let row = &self.now.rows[self.index];
        let own = origin.and_then(|origin| Some((origin, row_of(origin, row.id)?)));
        let scope = self.text.scope();
        let mut elem = match (own, near) {
            (Some((_, own)), _) => own.clone(),
            (None, Some(near)) => {
                let mut like = near.clone();
                fresh_row(&mut like);
                like
            }
            (None, None) => Elem::new(scope, "w:tr"),
        };
        if own.is_some_and(|(origin, _)| origin.is_second) {
            fresh_row(&mut elem);
        }
        let slots = self.slots(own.map(|(origin, _)| origin), cells);
        let trace = own.and_then(|(origin, _)| {
            let index = origin.was.row_index(row.id)?;
            Some((origin, index, origin.table.trace.rows.get(index)?))
        });

        // The cells of a new row look like the ones beside them.
        let beside: Vec<(Range<usize>, Elem)> = match own {
            Some(_) => Vec::new(),
            None => near.map(|near| self.cells_of(near)).unwrap_or_default(),
        };
        let mut nodes: Vec<Node> = Vec::new();
        let mut last: Option<Elem> = None;
        let mut is_same = own.is_some_and(|(origin, _)| !origin.is_second);
        for slot in slots.iter().filter(|slot| !slot.is_hole) {
            let was = slot.was.as_ref().and_then(|(trace, columns)| {
                let (origin, _) = own?;
                let elem = *origin.table.inside.get(&trace.place.start)?;
                Some((origin, elem, columns.clone()))
            });
            let like = || {
                let same = beside
                    .iter()
                    .find(|(columns, _)| columns.contains(&slot.columns.start));
                same.map(|(_, cell)| cell.clone()).or_else(|| last.clone())
            };
            let node = self.cell(
                slot,
                trace.map(|(_, index, _)| index),
                was,
                like(),
                cells,
                new,
            );
            is_same &= node.is_same;
            last = Some(node.elem.clone());
            nodes.push(node);
        }
        let count = trace.map_or(0, |(_, _, trace)| trace.cells.len());
        is_same &= nodes.len() == count;

        let old_header = trace.map(|(origin, index, _)| origin.was.rows[index].header);
        is_same &= self.row_props(&mut elem, &slots, trace, old_header);
        if is_same && let Some((_, own)) = own {
            return Node {
                was: Some(start(own)),
                elem: own.clone(),
                is_same: true,
            };
        }
        let places: HashSet<usize> = (trace.iter())
            .flat_map(|(_, _, trace)| trace.cells.iter().map(|cell| cell.place.start))
            .collect();
        let items = match own {
            Some(_) => arrange(&elem, &|place| places.contains(&place), nodes),
            None => nodes.into_iter().map(|node| node.elem.into()).collect(),
        };
        refill(&mut elem, items);
        Node {
            was: own
                .filter(|(origin, _)| !origin.is_second)
                .map(|(_, own)| start(own)),
            elem,
            is_same: false,
        }
    }

    /// The cells of the row as it is now, from left to right.
    fn slots(&self, origin: Option<&Origin<'r, 't>>, cells: &Cells) -> Vec<Slot<'r>> {
        let id = self.now.rows[self.index].id;
        let is_empty = |column: usize| {
            let here = cells.get(&(id, self.now.columns[column].id));
            here.is_none_or(Vec::is_empty)
        };
        let old = origin.and_then(|origin| {
            let index = origin.was.row_index(id)?;
            Some((&origin.was, &origin.table.trace.rows.get(index)?.cells))
        });
        let mut used: HashSet<usize> = HashSet::new();
        let mut slots = Vec::new();
        let mut column = 0;
        while column < self.now.columns.len() {
            let (rows, columns) = self.grid.area_at(self.index, column);
            let down = match (rows.len(), rows.start == self.index) {
                (1, _) => Down::Alone,
                (_, true) => Down::First,
                (_, false) => Down::Rest,
            };
            // Of the columns it takes, the first that the file had a cell
            // for says which one it is.
            let was = old.and_then(|(was, cells)| {
                let mut columns = self.now.columns[columns.clone()].iter();
                columns.find_map(|column| {
                    let at = was.column_index(column.id)?;
                    let place = cells.iter().position(|cell| cell.columns.contains(&at))?;
                    let cell = &cells[place];
                    used.insert(place).then(|| (cell, cell.columns.clone()))
                })
            });
            let had_none = old.is_some_and(|(was, cells)| {
                self.now.columns[columns.clone()].iter().all(|column| {
                    let at = was.column_index(column.id);
                    at.is_some_and(|at| !cells.iter().any(|cell| cell.columns.contains(&at)))
                })
            });
            slots.push(Slot {
                columns: columns.clone(),
                down,
                is_hole: had_none
                    && was.is_none()
                    && down == Down::Alone
                    && is_empty(columns.start),
                was,
            });
            column = columns.end.max(column + 1);
        }
        // A row can start later and end sooner than the table, but not have
        // gaps.
        let first = slots.iter().position(|slot| !slot.is_hole);
        let last = slots.iter().rposition(|slot| !slot.is_hole);
        if let (Some(first), Some(last)) = (first, last) {
            (slots[first..=last].iter_mut()).for_each(|slot| slot.is_hole = false);
        }
        slots
    }

    /// The cells of a row that was just written, by their columns.
    fn cells_of(&self, row: &Elem) -> Vec<(Range<usize>, Elem)> {
        let count = |elem: &Elem, path: &[&str]| {
            let value = elem.at(path).and_then(|elem| elem.attr("w:val"));
            value.and_then(|value| value.trim().parse::<usize>().ok())
        };
        let mut column = count(row, &["w:trPr", "w:gridBefore"]).unwrap_or(0);
        let mut cells = Vec::new();
        let mut open: Vec<&Elem> = vec![row];
        let mut found: Vec<&Elem> = Vec::new();
        while let Some(holder) = open.pop() {
            for child in holder.elements() {
                match child.name() {
                    "w:tc" => found.push(child),
                    "w:sdt" | "w:sdtContent" | "w:customXml" => open.push(child),
                    _ => {}
                }
            }
        }
        for cell in found {
            let span = count(cell, &["w:tcPr", "w:gridSpan"]).unwrap_or(1).max(1);
            cells.push((column..column + span, cell.clone()));
            column += span;
        }
        cells
    }

    /// Writes how the row is: whether it heads the table, and how much of
    /// the grid it leaves out. Tells whether that is as it was.
    fn row_props(
        &self,
        elem: &mut Elem,
        slots: &[Slot<'_>],
        trace: Option<(&Origin<'_, '_>, usize, &crate::import::trace::RowTrace)>,
        old_header: Option<bool>,
    ) -> bool {
        const ORDER: [&str; 3] = ["w:tblPrEx", "w:trPr", "w:tc"];
        let scope = elem.scope().clone();
        let mut is_same = true;
        let header = self.now.rows[self.index].header;
        let was_header = old_header.unwrap_or_else(|| {
            (elem.at(&["w:trPr", "w:tblHeader"])).is_some_and(|header| {
                !matches!(
                    header.attr("w:val").map(str::trim),
                    Some("0" | "false" | "off")
                )
            })
        });
        if was_header != header {
            is_same = false;
            let props = elem.child_or_insert("w:trPr", &ORDER);
            props.remove("w:tblHeader");
            if header {
                props
                    .items_mut()
                    .insert(0, Elem::new(&scope, "w:tblHeader").into());
            }
        }
        let holes = |slots: &mut dyn Iterator<Item = &Slot<'_>>| {
            let holes = slots.take_while(|slot| slot.is_hole);
            holes.map(|slot| slot.columns.clone()).collect::<Vec<_>>()
        };
        let before = holes(&mut slots.iter());
        let after = holes(&mut slots.iter().rev());
        let span = |holes: &[Range<usize>]| holes.iter().map(ExactSizeIterator::len).sum::<usize>();
        let count = |holes: &[Range<usize>]| {
            (span(holes), {
                let widths = holes
                    .iter()
                    .map(|columns| width_of(self.now, columns.clone()));
                widths.sum::<i64>()
            })
        };
        let old = trace.map_or(((0, 0), (0, 0)), |(origin, _, trace)| {
            let total = origin.was.columns.len();
            let first = trace.cells.first().map_or(0, |cell| cell.columns.start);
            let last = trace.cells.last().map_or(total, |cell| cell.columns.end);
            let width = |columns: Range<usize>| match columns.is_empty() {
                true => 0,
                false => width_of(&origin.was, columns),
            };
            ((first, width(0..first)), (total - last, width(last..total)))
        });
        let sides = [
            ("w:gridBefore", "w:wBefore", old.0, count(&before)),
            ("w:gridAfter", "w:wAfter", old.1, count(&after)),
        ];
        for (name, width, was, now) in sides {
            if trace.is_some() && was == now {
                continue;
            }
            if trace.is_none() && now.0 == 0 && elem.at(&["w:trPr", name]).is_none() {
                continue;
            }
            is_same = false;
            let props = elem.child_or_insert("w:trPr", &ORDER);
            props.remove(name);
            props.remove(width);
            if now.0 > 0 {
                let count = Elem::new(&scope, name).with("w:val", now.0.to_string());
                let width = Elem::new(&scope, width)
                    .with("w:w", now.1.to_string())
                    .with("w:type", "dxa");
                props.items_mut().splice(0..0, [count.into(), width.into()]);
            }
        }
        // A row that is like another says nothing of its own yet.
        let was = trace.filter(|(origin, _, _)| !origin.is_second);
        let was = was.map(|(origin, index, _)| &origin.was.rows[index]);
        let row = &self.now.rows[self.index];
        let edits = [
            (was.and_then(TableRow::inserted), row.inserted()),
            (was.and_then(TableRow::deleted), row.deleted()),
        ];
        for (side, (was, now)) in SIDES.iter().zip(edits) {
            if was == now {
                continue;
            }
            is_same = false;
            let props = elem.child_or_insert("w:trPr", &ORDER);
            side.iter().for_each(|name| props.remove(name));
            if let Some(edit) = now {
                let after = |item: &Item| {
                    let is_out = side == &SIDES[0] && (item.is("w:del") || item.is("w:moveFrom"));
                    is_out || item.is("w:trPrChange")
                };
                let at = props.items().iter().position(after);
                let at = at.unwrap_or(props.items().len());
                (props.items_mut()).insert(at, edit_elem(&scope, side, edit).into());
            }
        }
        if elem
            .child("w:trPr")
            .is_some_and(|props| props.items().is_empty())
        {
            elem.remove("w:trPr");
        }
        is_same
    }

    /// Writes a cell with what is in it now.
    fn cell(
        &self,
        slot: &Slot<'_>,
        old_row: Option<usize>,
        was: Option<(&Origin<'r, 't>, &'r Elem, Range<usize>)>,
        like: Option<Elem>,
        cells: &Cells,
        new: &mut NewText<'_>,
    ) -> Node {
        let row = self.now.rows[self.index].id;
        let column = self.now.columns[slot.columns.start].id;
        let here: &[usize] = match slot.down {
            Down::Rest => &[],
            _ => cells.get(&(row, column)).map_or(&[], Vec::as_slice),
        };
        let mut elem = match (&was, like) {
            (Some((_, elem, _)), _) => (*elem).clone(),
            (None, Some(like)) => fresh_cell(&like),
            (None, None) => Elem::new(self.text.scope(), "w:tc"),
        };
        // How it was: over how many columns, how wide, and how far down.
        let old = was.as_ref().and_then(|(origin, _, columns)| {
            let (rows, _) = self.old_grid?.area_at(old_row?, columns.start);
            let down = match (rows.len(), Some(rows.start) == old_row) {
                (1, _) => Down::Alone,
                (_, true) => Down::First,
                (_, false) => Down::Rest,
            };
            Some((columns.len(), width_of(&origin.was, columns.clone()), down))
        });
        let width = width_of(self.now, slot.columns.clone());
        let now = (slot.columns.len(), width, slot.down);
        let mut is_same = old == Some(now);
        if !is_same {
            cell_props(&mut elem, old, now);
        }
        if let Some((origin, _, _)) = &was
            && origin.was.borders != self.now.borders
        {
            is_same = false;
            if let Some(props) = elem.child_mut("w:tcPr") {
                props.remove("w:tcBorders");
            }
        }

        let is_piece = |place: usize| self.text.starts.contains(&place);
        let mut own: Vec<usize> = Vec::new();
        elem.walk(&mut |inner| {
            if inner.is("w:p") && is_piece(start(inner)) {
                own.push(start(inner));
            }
        });
        let nodes: Vec<Node> = (here.iter())
            .filter_map(|n| {
                let woven = new.woven[*n].take()?;
                Some(Node {
                    was: woven.was.map(|b| start(self.text.paragraphs[b].elem)),
                    elem: woven.elem,
                    is_same: woven.is_same,
                })
            })
            .collect();
        is_same &= own.len() == nodes.len()
            && (own.iter().zip(&nodes)).all(|(own, node)| node.is_same && node.was == Some(*own));
        if let Some((_, elem, _)) = &was
            && is_same
        {
            return Node {
                was: Some(start(elem)),
                elem: (*elem).clone(),
                is_same: true,
            };
        }
        // What a cell under a merged one held was not read, and is not to
        // come up when the cell is one of its own again.
        let was_hidden = old.is_some_and(|(_, _, down)| down == Down::Rest);
        let items = match was_hidden && slot.down != Down::Rest {
            true => nodes.into_iter().map(|node| node.elem.into()).collect(),
            false => arrange(&elem, &is_piece, nodes),
        };
        let at = was.as_ref().map(|(_, elem, _)| start(elem));
        let end = last_paragraph(&elem);
        refill(&mut elem, items);
        end_with_paragraph(&mut elem, end);
        Node {
            was: at,
            elem,
            is_same: false,
        }
    }
}

/// Changes the columns and rows a cell takes, and its width, from `was`
/// where that is known to `now`.
fn cell_props(
    elem: &mut Elem,
    was: Option<(usize, i64, Down)>,
    (columns, width, down): (usize, i64, Down),
) {
    let scope = elem.scope().clone();
    let props = elem.child_or_insert("w:tcPr", &["w:tcPr", "w:p"]);
    let order = order_in("w:tcPr");
    if was.is_none_or(|(_, old, _)| old != width) {
        let own = props.child("w:tcW").and_then(|own| own.attr("w:type"));
        // A share of the whole that the table was given stays one as long as
        // nothing else is known.
        if was.is_some() || own.is_none_or(|kind| kind == "dxa") {
            let elem = Elem::new(&scope, "w:tcW")
                .with("w:w", width.to_string())
                .with("w:type", "dxa");
            props.put(elem, order);
        }
    }
    if was.is_none_or(|(old, _, _)| old != columns) {
        props.remove("w:gridSpan");
        if columns > 1 {
            let elem = Elem::new(&scope, "w:gridSpan").with("w:val", columns.to_string());
            props.put(elem, order);
        }
    }
    if was.is_none_or(|(_, _, old)| old != down) {
        props.remove("w:vMerge");
        let merge = Elem::new(&scope, "w:vMerge");
        match down {
            Down::Alone => {}
            Down::First => props.put(merge.with("w:val", "restart"), order),
            Down::Rest => props.put(merge, order),
        }
    }
}

/// Takes off a copy of a row what there can be only one of, and what tells
/// of changes to the row itself.
fn fresh_row(row: &mut Elem) {
    row.remove_attr("w14:paraId");
    row.remove_attr("w14:textId");
    if let Some(props) = row.child_mut("w:trPr") {
        for name in ["w:ins", "w:del", "w:trPrChange"] {
            props.remove(name);
        }
    }
}

/// A new cell that looks like another.
fn fresh_cell(like: &Elem) -> Elem {
    let mut cell = like.clone();
    cell.items_mut().retain(|item| item.is("w:tcPr"));
    if let Some(props) = cell.child_mut("w:tcPr") {
        for name in ["w:cellIns", "w:cellDel", "w:cellMerge", "w:tcPrChange"] {
            props.remove(name);
        }
    }
    cell
}
