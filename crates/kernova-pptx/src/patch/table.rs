//! Changing a table (`a:tbl`) into what it is now.
//!
//! Rows and columns have no numbers of their own, so what is in them says
//! which is which. A new one looks like the one before it.

use super::Out;
use super::shape::Around;
use super::text::{TextPatch, solid};
use crate::PptxError;
use crate::export::slide::anchor_value;
use crate::import::styles::StyleLevel;
use kernova_ooxml::diff::{Same, common};
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{Table, TableCell, TextBody};

const TABLE_ORDER: &[&str] = &["a:tblPr", "a:tblGrid", "a:tr"];
const CELL_ORDER: &[&str] = &["a:txBody", "a:tcPr", "a:extLst"];
const CELL_PROPS_ORDER: &[&str] = &[
    "a:lnL",
    "a:lnR",
    "a:lnT",
    "a:lnB",
    "a:lnTlToBr",
    "a:lnBlToTr",
    "a:cell3D",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:headers",
    "a:extLst",
];

/// Changes the table in a `p:graphicFrame`.
pub(super) fn patch(
    out: &mut Out<'_, '_>,
    frame: &mut Elem,
    was: &Table,
    now: &Table,
    around: &Around<'_>,
) -> Result<(), PptxError> {
    let Some(table) = frame.at_mut(&["a:graphic", "a:graphicData", "a:tbl"]) else {
        return Ok(());
    };
    let scope = table.scope().clone();
    let mut rows: Vec<Elem> = table.children_named("a:tr").cloned().collect();
    // A row with too few or too many cells was put right when it was read.
    for (elem, row) in rows.iter_mut().zip(&was.rows) {
        mend(elem, row.cells.len());
    }
    while rows.len() < was.rows.len() {
        let mut elem = Elem::new(&scope, "a:tr").with("h", "0");
        mend(&mut elem, was.columns.len());
        rows.push(elem);
    }

    set_props(table, was, now);
    let columns = columns(was, now);
    let from_rows = align(
        &was.rows
            .iter()
            .map(|row| texts(&row.cells))
            .collect::<Vec<_>>(),
        &now.rows
            .iter()
            .map(|row| texts(&row.cells))
            .collect::<Vec<_>>(),
        was.columns.len() == now.columns.len(),
    );

    let grid = table.child_or_insert("a:tblGrid", TABLE_ORDER);
    let old: Vec<Elem> = grid.children_named("a:gridCol").cloned().collect();
    let mut last = None;
    grid.remove("a:gridCol");
    for (n, width) in now.columns.iter().enumerate() {
        let mut column = take_after(&old, columns[n], &mut last)
            .unwrap_or_else(|| Elem::new(&scope, "a:gridCol").with("w", ""));
        let was = columns[n].and_then(|column| was.columns.get(column));
        if was != Some(width) {
            column.set_attr("w", width.to_string());
        }
        grid.push(column);
    }

    let mut made: Vec<Item> = Vec::new();
    let covered = now.covered();
    let mut last_row = None;
    for (r, row) in now.rows.iter().enumerate() {
        let from = from_rows[r];
        let mut elem = take_after(&rows, from, &mut last_row).unwrap_or_else(|| {
            let mut elem = Elem::new(&scope, "a:tr").with("h", "0");
            mend(&mut elem, was.columns.len());
            elem
        });
        if from
            .and_then(|from| was.rows.get(from))
            .map(|row| row.height)
            != Some(row.height)
        {
            elem.set_attr("h", row.height.to_string());
        }
        let cells: Vec<Elem> = elem.children_named("a:tc").cloned().collect();
        let rest: Vec<Item> = elem
            .items()
            .iter()
            .filter(|item| item.as_elem().is_some_and(|elem| !elem.is("a:tc")))
            .cloned()
            .collect();
        let mut new: Vec<Item> = Vec::new();
        let mut last_cell = None;
        for (c, cell) in row.cells.iter().enumerate() {
            let column = columns[c];
            let mut elem = take_after(&cells, column, &mut last_cell)
                .unwrap_or_else(|| blank_cell(&scope_of(&elem)));
            let known = from.zip(column);
            let old = known.and_then(|(r, c)| was.cell(r, c));
            let blank;
            let old_cell = match old {
                Some(old) => old,
                None => {
                    // It looks like the one it was made from, and is empty.
                    clear(&mut elem);
                    let like = was.cell(
                        from.or(last_row).unwrap_or(0),
                        column.or(last_cell).unwrap_or(0),
                    );
                    blank = TableCell {
                        text: TextBody {
                            anchor: like.and_then(|cell| cell.text.anchor),
                            ..TextBody::default()
                        },
                        fill: like.and_then(|cell| cell.fill),
                        ..TableCell::default()
                    };
                    &blank
                }
            };
            change_cell(out, &mut elem, old_cell, cell, around)?;
            let old_span = known
                .filter(|_| old.is_some())
                .map(|(r, c)| span_of(was, r, c));
            if old_span != Some(span_of(now, r, c)) {
                set_spans(&mut elem, now, r, c, covered[r][c]);
            }
            new.push(elem.into());
        }
        new.extend(rest);
        *elem.items_mut() = new;
        made.push(elem.into());
    }
    table.remove("a:tr");
    table.items_mut().extend(made);
    Ok(())
}

fn scope_of(elem: &Elem) -> std::sync::Arc<kernova_ooxml::tree::Scope> {
    elem.scope().clone()
}

fn texts(cells: &[TableCell]) -> Vec<String> {
    cells.iter().map(|cell| cell.text.plain_text()).collect()
}

/// Which of the old rows each new one is.
fn align<T: PartialEq>(was: &[T], now: &[T], comparable: bool) -> Vec<Option<usize>> {
    let mut found = vec![None; now.len()];
    if was.len() == now.len() {
        // None came and none went.
        for (n, slot) in found.iter_mut().enumerate() {
            *slot = Some(n);
        }
        return found;
    }
    let mut same = if comparable {
        common(was, now)
    } else {
        Vec::new()
    };
    same.push(Same {
        a: was.len(),
        b: now.len(),
        length: 0,
    });
    let (mut a, mut b) = (0, 0);
    for stretch in same {
        // Changed ones are in the order they were.
        for n in 0..(stretch.a - a).min(stretch.b - b) {
            found[b + n] = Some(a + n);
        }
        for n in 0..stretch.length {
            found[stretch.b + n] = Some(stretch.a + n);
        }
        (a, b) = (stretch.a + stretch.length, stretch.b + stretch.length);
    }
    found
}

fn columns(was: &Table, now: &Table) -> Vec<Option<usize>> {
    let texts = |table: &Table| -> Vec<Vec<String>> {
        (0..table.columns.len())
            .map(|column| {
                let cells = table.rows.iter().filter_map(|row| row.cells.get(column));
                cells.map(|cell| cell.text.plain_text()).collect()
            })
            .collect()
    };
    align(&texts(was), &texts(now), was.rows.len() == now.rows.len())
}

/// The element for something that was number `from`, or a copy of the last
/// one, or of the first, for a new one.
fn take_after(old: &[Elem], from: Option<usize>, last: &mut Option<usize>) -> Option<Elem> {
    if let Some(elem) = from.and_then(|from| old.get(from)) {
        *last = from;
        return Some(elem.clone());
    }
    let mut copy = old.get(last.unwrap_or(0))?.clone();
    // Rows and columns have ids that PowerPoint gives out.
    copy.remove("a:extLst");
    Some(copy)
}

/// Gives a row as many cells as the table has columns.
fn mend(row: &mut Elem, columns: usize) {
    let count = row.children_named("a:tc").count();
    if count > columns {
        let mut left = columns;
        row.items_mut().retain(|item| {
            if !item.is("a:tc") {
                return true;
            }
            left = left.wrapping_sub(1);
            left < columns
        });
    }
    let scope = scope_of(row);
    for _ in count..columns {
        row.insert_ordered(blank_cell(&scope), &["a:tc", "a:extLst"]);
    }
}

fn blank_cell(scope: &std::sync::Arc<kernova_ooxml::tree::Scope>) -> Elem {
    let body = Elem::new(scope, "a:txBody")
        .holding(Elem::new(scope, "a:bodyPr"))
        .holding(Elem::new(scope, "a:lstStyle"))
        .holding(Elem::new(scope, "a:p"));
    Elem::new(scope, "a:tc")
        .holding(body)
        .holding(Elem::new(scope, "a:tcPr"))
}

/// Takes the text out of a cell, but for how it looks.
fn clear(cell: &mut Elem) {
    let Some(body) = cell.child_mut("a:txBody") else {
        return;
    };
    let mut first = true;
    body.items_mut()
        .retain(|item| !item.is("a:p") || std::mem::take(&mut first));
    let Some(paragraph) = body.child_mut("a:p") else {
        return;
    };
    let props = paragraph
        .elements()
        .find_map(|run| run.child("a:rPr"))
        .or_else(|| paragraph.child("a:endParaRPr"))
        .cloned();
    paragraph.items_mut().retain(|item| item.is("a:pPr"));
    if let Some(props) = props {
        let mut end = Elem::new(paragraph.scope(), "a:endParaRPr");
        for (name, value) in props.attrs() {
            end.set_attr(name, value);
        }
        end.items_mut().extend(
            props
                .items()
                .iter()
                .filter(|item| !item.is("a:hlinkClick") && !item.is("a:hlinkMouseOver"))
                .cloned(),
        );
        paragraph.push(end);
    }
}

fn change_cell(
    out: &mut Out<'_, '_>,
    elem: &mut Elem,
    was: &TableCell,
    now: &TableCell,
    around: &Around<'_>,
) -> Result<(), PptxError> {
    if was.text.paragraphs != now.text.paragraphs {
        if elem.child("a:txBody").is_none()
            && let Some(body) = blank_cell(&scope_of(elem)).child("a:txBody")
        {
            elem.insert_ordered(body.clone(), CELL_ORDER);
        }
        let context = around.context();
        let mut patch = TextPatch {
            context: &context,
            font_color: None,
            inherited: &|_| (StyleLevel::default(), StyleLevel::default()),
            link: &mut |target| out.link(target),
            indent: true,
        };
        if let Some(body) = elem.child_mut("a:txBody") {
            patch.paragraphs(body, &now.text.paragraphs)?;
        }
    }
    if was.text.anchor != now.text.anchor {
        elem.child_or_insert("a:tcPr", CELL_ORDER)
            .put_attr("anchor", now.text.anchor.map(anchor_value));
    }
    if was.fill != now.fill {
        let props = elem.child_or_insert("a:tcPr", CELL_ORDER);
        for name in [
            "a:noFill",
            "a:solidFill",
            "a:gradFill",
            "a:blipFill",
            "a:pattFill",
            "a:grpFill",
        ] {
            props.remove(name);
        }
        if let Some(color) = now.fill {
            props.insert_ordered(
                solid(props, color, &around.context().colors),
                CELL_PROPS_ORDER,
            );
        }
    }
    Ok(())
}

/// How a cell stands to the one that covers it, itself if none does: how
/// far down and to the right of it, and how far that one spans.
fn span_of(table: &Table, row: usize, column: usize) -> (usize, usize, u32, u32) {
    let (r, c) = table.owner(row, column);
    let owner = table.cell(r, c);
    (
        row - r,
        column - c,
        owner.map_or(1, |cell| cell.row_span),
        owner.map_or(1, |cell| cell.column_span),
    )
}

/// Says how far a cell spans, or that another covers it. One beside the
/// cell that covers it repeats how far that one goes down, and one below it
/// how far to the right.
fn set_spans(elem: &mut Elem, table: &Table, row: usize, column: usize, covered: bool) {
    let (down, right, rows, columns) = span_of(table, row, column);
    let (down, right) = (covered && down > 0, covered && right > 0);
    let span = |n: u32, says: bool| (says && n > 1).then(|| n.to_string());
    elem.put_attr("rowSpan", span(rows, !down).as_deref());
    elem.put_attr("gridSpan", span(columns, !right).as_deref());
    elem.put_attr("hMerge", right.then_some("1"));
    elem.put_attr("vMerge", down.then_some("1"));
}

fn set_props(table: &mut Elem, was: &Table, now: &Table) {
    if was.first_row == now.first_row && was.band_rows == now.band_rows && was.style == now.style {
        return;
    }
    let props = table.child_or_insert("a:tblPr", TABLE_ORDER);
    if was.first_row != now.first_row {
        props.put_attr("firstRow", now.first_row.then_some("1"));
    }
    if was.band_rows != now.band_rows {
        props.put_attr("bandRow", now.band_rows.then_some("1"));
    }
    if was.style != now.style {
        props.remove("a:tableStyle");
        props.remove("a:tableStyleId");
        if let Some(style) = &now.style {
            let mut id = Elem::new(props.scope(), "a:tableStyleId");
            id.set_text(style);
            props.insert_ordered(
                id,
                &[
                    "a:noFill",
                    "a:solidFill",
                    "a:gradFill",
                    "a:blipFill",
                    "a:pattFill",
                    "a:grpFill",
                    "a:effectLst",
                    "a:effectDag",
                    "a:tableStyle",
                    "a:tableStyleId",
                    "a:extLst",
                ],
            );
        }
    }
}
