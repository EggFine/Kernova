//! Rows and columns put in a table or taken out.
//!
//! One row or column is one change, so that what others do meanwhile in the
//! rest of the table is where it was, and two who put in rows both find
//! theirs. Rows and columns are the same here but for the direction: a
//! *line* is one of either, and a cell's place *along* is the number of its
//! line, and *across* that in its line.

use crate::attribute::{InTable, ShapeAttribute};
use crate::meet::gone_with;
use crate::step::{Step, TextPlace};
use crate::{
    EditError, MAX_TABLE_SIZE, Shape, ShapeId, ShapeKind, SlideId, Table, TableCell, TableRow,
    TextDelta, TextParagraph, Transaction, Tx,
};
use kernova_history::{Change, Clash, Met, Priority, Side};
use std::ops::Range;

/// Which lines of a table are meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAxis {
    Rows,
    Columns,
}

/// A row, or a column.
#[derive(Clone, Debug, PartialEq)]
pub struct TableLine {
    /// How high the row is, or how wide the column.
    pub size: i64,
    /// Its cells. None of them reaches into the next line.
    pub cells: Vec<TableCell>,
}

/// A row or a column that is put in or taken out.
#[derive(Clone, Debug, PartialEq)]
pub struct LineChange {
    pub axis: TableAxis,
    pub at: usize,
    pub line: TableLine,
    /// Whether it is put in, and not taken out.
    pub put_in: bool,
    /// How many lines there are without it.
    pub others: usize,
    /// The merged cells it is part of, each by its place along and across,
    /// in order: they get one line longer with it.
    pub within: Vec<(usize, usize)>,
}

impl TableAxis {
    fn other(self) -> Self {
        match self {
            TableAxis::Rows => TableAxis::Columns,
            TableAxis::Columns => TableAxis::Rows,
        }
    }

    /// A row and a column as places along and across, and those as a row
    /// and a column.
    pub(crate) fn turned(self, (one, two): (usize, usize)) -> (usize, usize) {
        match self {
            TableAxis::Rows => (one, two),
            TableAxis::Columns => (two, one),
        }
    }

    /// How many lines a cell covers, and how many places in them.
    fn span(self, cell: &TableCell) -> (u32, u32) {
        match self {
            TableAxis::Rows => (cell.row_span, cell.column_span),
            TableAxis::Columns => (cell.column_span, cell.row_span),
        }
    }

    fn set_span(self, cell: &mut TableCell, (along, across): (u32, u32)) {
        (cell.row_span, cell.column_span) = match self {
            TableAxis::Rows => (along, across),
            TableAxis::Columns => (across, along),
        };
    }
}

impl Table {
    /// How many rows or columns there are.
    pub fn count(&self, axis: TableAxis) -> usize {
        match axis {
            TableAxis::Rows => self.rows.len(),
            TableAxis::Columns => self.columns.len(),
        }
    }

    fn cell_of(&self, axis: TableAxis, place: (usize, usize)) -> Option<&TableCell> {
        let (row, column) = axis.turned(place);
        self.cell(row, column)
    }

    fn cell_of_mut(&mut self, axis: TableAxis, place: (usize, usize)) -> Option<&mut TableCell> {
        let (row, column) = axis.turned(place);
        self.rows.get_mut(row)?.cells.get_mut(column)
    }

    fn line(&self, axis: TableAxis, at: usize) -> Option<TableLine> {
        match axis {
            TableAxis::Rows => self.rows.get(at).map(|row| TableLine {
                size: row.height,
                cells: row.cells.clone(),
            }),
            TableAxis::Columns => {
                let cells = self.rows.iter().map(|row| row.cells.get(at).cloned());
                Some(TableLine {
                    size: *self.columns.get(at)?,
                    cells: cells.collect::<Option<_>>()?,
                })
            }
        }
    }

    /// The merged cells that a line at a place is part of, whether it is
    /// there or would be put in.
    fn around(&self, axis: TableAxis, at: usize) -> Vec<(usize, usize)> {
        let mut around = Vec::new();
        for along in 0..at.min(self.count(axis)) {
            for across in 0..self.count(axis.other()) {
                let cell = self.cell_of(axis, (along, across));
                let span = cell.map_or(1, |cell| axis.span(cell).0);
                if at < along + span as usize {
                    around.push((along, across));
                }
            }
        }
        around
    }

    /// Makes a change to its lines, or gives `false` if it does not fit.
    pub(crate) fn make_line(&mut self, change: &LineChange) -> bool {
        let LineChange {
            axis,
            at,
            line,
            put_in,
            others,
            within,
        } = change;
        let (axis, at) = (*axis, *at);
        let around = self.around(axis, at);
        let fits = match put_in {
            true => {
                self.count(axis) == *others
                    && at <= *others
                    && line.cells.len() == self.count(axis.other())
                    && around.iter().all(|place| within.contains(place))
                    && within.iter().all(|place| {
                        let cell = self.cell_of(axis, *place);
                        let end = cell.map(|cell| place.0 + axis.span(cell).0 as usize);
                        place.0 < at && end.is_some_and(|end| at <= end)
                    })
            }
            false => {
                self.count(axis) == others + 1
                    && around == *within
                    && self.line(axis, at).as_ref() == Some(line)
            }
        };
        if !fits || line.cells.iter().any(|cell| axis.span(cell).0 != 1) {
            return false;
        }
        for place in within {
            if let Some(cell) = self.cell_of_mut(axis, *place) {
                let (along, across) = axis.span(cell);
                let along = if *put_in { along + 1 } else { along - 1 };
                axis.set_span(cell, (along, across));
            }
        }
        match (axis, put_in) {
            (TableAxis::Rows, true) => self.rows.insert(
                at,
                TableRow {
                    height: line.size,
                    cells: line.cells.clone(),
                },
            ),
            (TableAxis::Rows, false) => drop(self.rows.remove(at)),
            (TableAxis::Columns, true) => {
                self.columns.insert(at, line.size);
                for (row, cell) in self.rows.iter_mut().zip(&line.cells) {
                    row.cells.insert(at, cell.clone());
                }
            }
            (TableAxis::Columns, false) => {
                self.columns.remove(at);
                for row in &mut self.rows {
                    row.cells.remove(at);
                }
            }
        }
        true
    }

    fn insertion(&self, axis: TableAxis, at: usize, line: TableLine) -> LineChange {
        LineChange {
            axis,
            at,
            line,
            put_in: true,
            others: self.count(axis),
            within: self.around(axis, at),
        }
    }

    /// The change that takes a line out, once no cell of it reaches into
    /// the next.
    fn removal(&self, axis: TableAxis, at: usize) -> Option<LineChange> {
        Some(LineChange {
            axis,
            at,
            line: self.line(axis, at)?,
            put_in: false,
            others: self.count(axis).checked_sub(1)?,
            within: self.around(axis, at),
        })
    }
}

impl LineChange {
    pub(crate) fn inverted(&self) -> Self {
        LineChange {
            put_in: !self.put_in,
            ..self.clone()
        }
    }

    /// Where a row and a column are after the change, or `None` if they are
    /// taken out.
    pub(crate) fn moved(&self, cell: (usize, usize)) -> Option<(usize, usize)> {
        let (along, across) = self.axis.turned(cell);
        let along = self.moved_line(along)?;
        Some(self.axis.turned((along, across)))
    }

    /// Where a line is after the change.
    pub(crate) fn moved_line(&self, along: usize) -> Option<usize> {
        match self.put_in {
            true => Some(along + usize::from(along >= self.at)),
            false if along == self.at => None,
            false => Some(along - usize::from(along > self.at)),
        }
    }

    /// Those of the merged cells that are still there after another change,
    /// where they are then.
    fn within_after(&self, other: &LineChange) -> Vec<(usize, usize)> {
        let is_same = self.axis == other.axis;
        let place = |(along, across): (usize, usize)| match is_same {
            true => Some((other.moved_line(along)?, across)),
            false => Some((along, other.moved_line(across)?)),
        };
        self.within.iter().filter_map(|at| place(*at)).collect()
    }

    /// It after another change, but for its own place and its cells.
    fn after(&self, other: &LineChange) -> Self {
        let others = match (self.axis == other.axis, other.put_in) {
            (true, true) => self.others + 1,
            (true, false) => self.others - 1,
            _ => self.others,
        };
        LineChange {
            others,
            within: self.within_after(other),
            ..self.clone()
        }
    }

    fn sorted(mut self) -> Self {
        self.within.sort_unstable();
        self.within.dedup();
        self
    }
}

/// The table a change is made to.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub slide: SlideId,
    pub shape: ShapeId,
}

impl Place {
    pub fn line(self, change: LineChange) -> Step {
        Step::Line {
            slide: self.slide,
            shape: self.shape,
            change: Box::new(change),
        }
    }

    pub fn set(self, change: Change<ShapeAttribute>) -> Step {
        Step::SetShape {
            slide: self.slide,
            shape: self.shape,
            change: Box::new(change),
        }
    }

    /// The change of how much a cell covers, if there is any: `at` and the
    /// spans are along and across an axis.
    fn span(
        self,
        axis: TableAxis,
        at: (usize, usize),
        [old, new]: [(u32, u32); 2],
    ) -> Option<Step> {
        let (row, column) = axis.turned(at);
        let span = |(along, across): (u32, u32)| {
            let span = match axis {
                TableAxis::Rows => (along, across),
                TableAxis::Columns => (across, along),
            };
            ShapeAttribute::CellSpan(row, column, span)
        };
        (old != new).then(|| self.set(Change::new(span(old), span(new))))
    }
}

type Meeting = Result<Met<Step>, Clash>;

fn turned(met: Met<Step>) -> Met<Step> {
    Met {
        a: met.b,
        b: met.a,
        lost: (met.lost.1, met.lost.0),
    }
}

fn turned_clash(clash: Clash) -> Clash {
    match clash {
        Clash::Loses(Side::A) => Clash::Loses(Side::B),
        Clash::Loses(Side::B) => Clash::Loses(Side::A),
        Clash::Loser => Clash::Loser,
    }
}

/// Two changes to the lines of one table.
pub(crate) fn lines_meet(
    place: Place,
    a: &LineChange,
    b: &LineChange,
    priority: Priority,
) -> Meeting {
    match (a.axis == b.axis, a.put_in, b.put_in) {
        (true, true, true) => both_put_in(place, a, b, priority),
        (true, false, false) => both_taken_out(place, a, b),
        (true, true, false) => Ok(beside(place, a, b)),
        (true, false, true) => Ok(turned(beside(place, b, a))),
        (false, true, true) => Ok(match a.axis {
            TableAxis::Rows => crossing(place, a, b),
            TableAxis::Columns => turned(crossing(place, b, a)),
        }),
        (false, true, false) => Ok(crossed_out(place, a, b)),
        (false, false, true) => Ok(turned(crossed_out(place, b, a))),
        (false, false, false) => {
            let after = |one: &LineChange, other: &LineChange| {
                let mut after = one.after(other);
                let axis = one.axis;
                for (i, _) in other.within.iter().filter(|(_, at)| *at == one.at) {
                    let cell = &mut after.line.cells[*i];
                    let (along, across) = axis.span(cell);
                    axis.set_span(cell, (along, across - 1));
                }
                after.line.cells.remove(other.at);
                place.line(after)
            };
            Ok(Met::both(after(a, b), after(b, a)))
        }
    }
}

fn both_put_in(place: Place, a: &LineChange, b: &LineChange, priority: Priority) -> Meeting {
    if a.others + 2 > MAX_TABLE_SIZE {
        return Err(Clash::Loser);
    }
    // At one place, the one goes first that goes on with a merged cell that
    // ends there.
    let goes_on = |one: &LineChange, other: &LineChange| {
        let mut within = one.within.iter();
        within.any(|cell| !other.within.contains(cell))
    };
    let a_first = match (goes_on(a, b), goes_on(b, a)) {
        _ if a.at != b.at => a.at < b.at,
        (true, true) => return Err(Clash::Loser),
        (true, false) => true,
        (false, true) => false,
        (false, false) => priority.left == Side::A,
    };
    let after = |one: &LineChange, other: &LineChange, is_first: bool| {
        place.line(LineChange {
            at: one.at + usize::from(!is_first),
            ..one.after(other)
        })
    };
    Ok(Met::both(after(a, b, a_first), after(b, a, !a_first)))
}

fn both_taken_out(place: Place, a: &LineChange, b: &LineChange) -> Meeting {
    if a.at == b.at {
        return Ok(Met::default());
    }
    // One line stays.
    if a.others < 2 {
        return Err(Clash::Loser);
    }
    let after = |one: &LineChange, other: &LineChange| {
        place.line(LineChange {
            at: one.at - usize::from(one.at > other.at),
            ..one.after(other)
        })
    };
    Ok(Met::both(after(a, b), after(b, a)))
}

/// A line put in and another taken out, both rows or both columns.
fn beside(place: Place, put_in: &LineChange, gone: &LineChange) -> Met<Step> {
    // A merged cell may go on with the line put in that is only one line
    // now, and that goes.
    let ends = put_in.within.iter().filter(|(along, _)| *along == gone.at);
    let ends = ends.filter_map(|(along, across)| {
        let span = put_in.axis.span(&gone.line.cells[*across]).1;
        place.span(put_in.axis, (*along, *across), [(2, span), (1, span)])
    });
    let mut second: Vec<Step> = ends.collect();
    second.push(place.line(LineChange {
        at: gone.at + usize::from(gone.at >= put_in.at),
        ..gone.after(put_in)
    }));
    let first = place.line(LineChange {
        at: put_in.at - usize::from(put_in.at > gone.at),
        ..put_in.after(gone)
    });
    Met::new([first], second)
}

/// The cell of a line put in that covers the place of a line across it as
/// well as the one before that.
fn covering(line: &LineChange, across: &LineChange) -> Option<usize> {
    let cells = line.line.cells.iter().enumerate();
    let mut covering = cells.filter(|(i, cell)| {
        let span = line.axis.span(cell).1 as usize;
        *i < across.at && across.at < i + span
    });
    covering.next().map(|(i, _)| i)
}

/// Makes a cell of a line cover more or fewer of the lines across it.
fn stretch(change: &mut LineChange, cell: usize, by: impl Fn(u32) -> u32) {
    let axis = change.axis;
    let cell = &mut change.line.cells[cell];
    let (along, across) = axis.span(cell);
    axis.set_span(cell, (along, by(across)));
}

/// A row and a column that are both put in. The cell in both is empty.
fn crossing(place: Place, row: &LineChange, column: &LineChange) -> Met<Step> {
    let (mut row_after, mut column_after) = (row.after(column), column.after(row));
    let wide = covering(row, column);
    let high = covering(column, row);
    let mut first = Vec::new();
    if let Some(wide) = wide {
        stretch(&mut row_after, wide, |span| span + 1);
        column_after.within.push((wide, row.at));
    }
    if let Some(high) = high {
        let span = column.axis.span(&column.line.cells[high]).1;
        if wide.is_none() {
            stretch(&mut column_after, high, |span| span + 1);
            row_after.within.push((high, column.at));
        } else {
            // Not both can cover it.
            stretch(&mut column_after, high, |_| 1);
            first.extend(place.span(row.axis, (high, column.at), [(span, 1), (1, 1)]));
        }
    }
    let empty = TableCell::default;
    row_after.line.cells.insert(column.at, empty());
    column_after.line.cells.insert(row.at, empty());
    first.push(place.line(row_after.sorted()));
    Met::new(first, [place.line(column_after.sorted())])
}

/// A row put in and a column taken out, or the other way round.
fn crossed_out(place: Place, put_in: &LineChange, gone: &LineChange) -> Met<Step> {
    let (mut first, mut gone_after) = (put_in.after(gone), gone.after(put_in));
    let mut second = Vec::new();
    if let Some(cell) = covering(put_in, gone) {
        stretch(&mut first, cell, |span| span - 1);
        gone_after.within.push((cell, put_in.at));
    }
    // The first of merged cells in the line put in goes, and they with it.
    let span = put_in.axis.span(&put_in.line.cells[gone.at]);
    second.extend(place.span(put_in.axis, (put_in.at, gone.at), [span, (1, 1)]));
    stretch(&mut first, gone.at, |_| 1);
    for (cell, _) in put_in.within.iter().filter(|(_, at)| *at == gone.at) {
        stretch(&mut gone_after, *cell, |span| span + 1);
    }
    let cell = first.line.cells.remove(gone.at);
    gone_after.line.cells.insert(put_in.at, cell);
    second.push(place.line(gone_after.sorted()));
    Met::new([place.line(first)], second)
}

/// A setting or a text of a table's cell, row or column, and a change to
/// its lines.
pub(crate) fn part_meets_line(
    place: Place,
    change: &Change<ShapeAttribute>,
    line: &LineChange,
) -> Meeting {
    use ShapeAttribute as A;
    if let (A::CellSpan(row, column, old), A::CellSpan(_, _, new)) = (&change.old, &change.new) {
        return span_meets_line(place, (*row, *column), [*old, *new], line);
    }
    let both = || {
        Ok(Met::both(
            place.set(change.clone()),
            place.line(line.clone()),
        ))
    };
    let Some(at) = change.new.place_in_table() else {
        return both();
    };
    let is_there = match at {
        InTable::Cell(row, column) => line.moved((row, column)).map(|(r, c)| InTable::Cell(r, c)),
        InTable::Line(axis, at) if axis == line.axis => {
            line.moved_line(at).map(|at| InTable::Line(axis, at))
        }
        other => Some(other),
    };
    match is_there {
        Some(now) if now == at => both(),
        Some(now) => {
            let moved = Change::new(change.old.placed(now), change.new.placed(now));
            Ok(Met::both(place.set(moved), place.line(line.clone())))
        }
        // It goes with the line.
        None => {
            let mut line = line.clone();
            match (&change.new, at) {
                (A::ColumnWidth(_, size) | A::RowHeight(_, size), _) => line.line.size = *size,
                (new, InTable::Cell(row, column)) => {
                    let (_, across) = line.axis.turned((row, column));
                    new.put_in_cell(&mut line.line.cells[across]);
                }
                _ => {}
            }
            Ok(gone_with(place.line(line)))
        }
    }
}

/// How much a cell covers, and a change to the lines.
fn span_meets_line(
    place: Place,
    cell: (usize, usize),
    spans: [(u32, u32); 2],
    line: &LineChange,
) -> Meeting {
    let axis = line.axis;
    let (along, across) = axis.turned(cell);
    let [old, new] = spans.map(|(rows, columns)| match axis {
        TableAxis::Rows => (rows, columns),
        TableAxis::Columns => (columns, rows),
    });
    if along >= line.at && (line.put_in || along > line.at) {
        let along = line.moved_line(along).unwrap_or(along);
        let change = place.span(axis, (along, across), [old, new]);
        return Ok(Met::new(
            change.into_iter().collect::<Vec<_>>(),
            [place.line(line.clone())],
        ));
    }
    let mut after = line.clone();
    if along == line.at {
        // Its row goes, say, and others were merged into it.
        if new.0 > 1 {
            return Err(Clash::Loses(Side::A));
        }
        stretch(&mut after, across, |_| new.1);
        return Ok(gone_with(place.line(after)));
    }
    let was = line.within.contains(&(along, across));
    let end = along + new.0 as usize;
    let is = line.at < end || line.put_in && was && line.at == end && old.0 == new.0;
    let mut change = Vec::new();
    after.within.retain(|cell| *cell != (along, across));
    if is {
        after.within.push((along, across));
    }
    if line.put_in {
        // What is covered now covers nothing itself.
        let covers =
            |at: usize, span: u32| at < across + new.1 as usize && across < at + span as usize;
        for (i, cell) in line.line.cells.iter().enumerate() {
            let span = axis.span(cell).1;
            if is && span > 1 && covers(i, span) {
                stretch(&mut after, i, |_| 1);
                change.extend(place.span(axis, (line.at, i), [(1, span), (1, 1)]));
            }
        }
        after.within.retain(|(one, at)| {
            let is_covered =
                (*one, *at) != (along, across) && (along..end).contains(one) && covers(*at, 1);
            if is_covered {
                change.extend(place.span(axis, (*one, *at), [(2, 1), (1, 1)]));
            }
            !is_covered
        });
    }
    let by = |span: (u32, u32), is_within: bool| match (is_within, line.put_in) {
        (false, _) => span,
        (true, true) => (span.0 + 1, span.1),
        (true, false) => (span.0 - 1, span.1),
    };
    change.extend(place.span(axis, (along, across), [by(old, was), by(new, is)]));
    Ok(Met::new(change, [place.line(after.sorted())]))
}

/// Letters typed in a cell, and a change to the lines.
pub(crate) fn text_meets_line(
    place: Place,
    (row, column): (usize, usize),
    delta: &TextDelta,
    line: &LineChange,
) -> Meeting {
    if let Some((row, column)) = line.moved((row, column)) {
        let text = Step::Text {
            slide: place.slide,
            place: TextPlace::Cell(place.shape, row, column),
            delta: delta.clone(),
        };
        return Ok(Met::both(text, place.line(line.clone())));
    }
    let mut line = line.clone();
    let (_, across) = line.axis.turned((row, column));
    let text = &mut line.line.cells[across].text.paragraphs;
    *text = delta.apply(text).ok_or(Clash::Loses(Side::A))?;
    Ok(gone_with(place.line(line)))
}

/// How alike two lines are: how many cells say the same and are filled
/// alike, above all those that say something.
fn likeness(a: &TableLine, b: &TableLine) -> u32 {
    let cells = a.cells.iter().zip(&b.cells);
    let alike = cells.filter(|(a, b)| a.text == b.text && a.fill == b.fill);
    alike
        .map(|(a, _)| if a.text.is_empty() { 1 } else { 4 })
        .sum()
}

/// Which of the lines `long` has are not among those of `short`, so that
/// the rest are as like them as can be.
fn left_over(long: &[TableLine], short: &[TableLine]) -> Vec<usize> {
    let more = long.len() - short.len();
    let across = long.first().map_or(0, |line| line.cells.len());
    // What a table of thousands of cells has is not looked for: they go at
    // the first place where the two differ.
    if short.len() * (more + 1) * across > 2_000_000 {
        let same = long.iter().zip(short).take_while(|(a, b)| a == b).count();
        return (same..same + more).collect();
    }
    // The best there is for the lines from `at` on once `skipped` are left
    // out: how alike, and whether the next one is.
    let mut best = vec![vec![(0u32, false); more + 1]; short.len() + 1];
    for skipped in 0..more {
        best[short.len()][skipped].1 = true;
    }
    for at in (0..short.len()).rev() {
        for skipped in (0..=more).rev() {
            let paired = likeness(&long[at + skipped], &short[at]) + best[at + 1][skipped].0;
            let skips = (skipped < more).then(|| best[at][skipped + 1].0);
            best[at][skipped] = match skips {
                Some(skips) if skips > paired => (skips, true),
                _ => (paired, false),
            };
        }
    }
    let (mut at, mut skipped) = (0, 0);
    let mut left_over = Vec::with_capacity(more);
    while skipped < more {
        if best[at][skipped].1 {
            left_over.push(at + skipped);
            skipped += 1;
        } else {
            at += 1;
        }
    }
    left_over
}

impl Table {
    fn lines(&self, axis: TableAxis) -> Vec<TableLine> {
        let lines = (0..self.count(axis)).map(|at| self.line(axis, at));
        lines.collect::<Option<_>>().unwrap_or_default()
    }

    /// Gives the table as many rows and columns as another version of it
    /// has, and tells the steps for that. Those that both have are like
    /// each other then, but not the same. `None` when both numbers differ:
    /// there is no telling what went where.
    pub(crate) fn line_steps_to(&mut self, place: Place, new: &Table) -> Option<Vec<Step>> {
        let differs = |axis: &TableAxis| self.count(*axis) != new.count(*axis);
        let axes = [TableAxis::Rows, TableAxis::Columns];
        let mut axes = axes.into_iter().filter(differs);
        let axis = axes.next()?;
        if axes.next().is_some() {
            return None;
        }
        let (old_lines, new_lines) = (self.lines(axis), new.lines(axis));
        let mut steps = Vec::new();
        if old_lines.len() < new_lines.len() {
            for at in left_over(&new_lines, &old_lines) {
                let mut line = new_lines[at].clone();
                self.fit(axis, at, &mut line);
                let change = self.insertion(axis, at, line);
                self.make_line(&change).then_some(())?;
                steps.push(place.line(change));
            }
        } else {
            for at in left_over(&old_lines, &new_lines).into_iter().rev() {
                steps.extend(self.cut_short(place, axis, at));
                let change = self.removal(axis, at)?;
                self.make_line(&change).then_some(())?;
                steps.push(place.line(change));
            }
        }
        Some(steps)
    }

    /// Lets no cell of a line reach beyond it, and tells the steps for that.
    fn cut_short(&mut self, place: Place, axis: TableAxis, at: usize) -> Vec<Step> {
        let mut steps = Vec::new();
        for across in 0..self.count(axis.other()) {
            if let Some(cell) = self.cell_of_mut(axis, (at, across)) {
                let span = axis.span(cell);
                axis.set_span(cell, (1, span.1));
                steps.extend(place.span(axis, (at, across), [span, (1, span.1)]));
            }
        }
        steps
    }

    /// Makes a line one that can be put in at a place: its cells are of
    /// that line alone, and what is covered there covers nothing.
    fn fit(&self, axis: TableAxis, at: usize, line: &mut TableLine) {
        let mut covered = vec![false; line.cells.len()];
        for place in self.around(axis, at) {
            let span = self
                .cell_of(axis, place)
                .map_or(1, |cell| axis.span(cell).1);
            let covers = covered.iter_mut().skip(place.1).take(span as usize);
            covers.for_each(|covered| *covered = true);
        }
        for (across, cell) in line.cells.iter_mut().enumerate() {
            let span = axis.span(cell).1;
            let mut covers = covered.iter().skip(across).take(span as usize);
            let span = if covers.any(|covered| *covered) {
                1
            } else {
                span
            };
            axis.set_span(cell, (1, span));
        }
    }

    /// An empty line that looks like the one at `like`, for a place.
    fn like(&self, axis: TableAxis, like: usize, at: usize) -> Option<TableLine> {
        let mut line = self.line(axis, like)?;
        for (across, cell) in line.cells.iter_mut().enumerate() {
            // Cells that are one there are one here.
            let shown = self.owner_of(axis, (like, across));
            let span = match shown {
                (_, first) if first == across => self
                    .cell_of(axis, shown)
                    .map_or(1, |cell| axis.span(cell).1),
                _ => 1,
            };
            axis.set_span(cell, (1, span));
            let first = cell.text.paragraphs.first().cloned().unwrap_or_default();
            cell.text.paragraphs = vec![TextParagraph {
                runs: Vec::new(),
                ..first
            }];
        }
        self.fit(axis, at, &mut line);
        Some(line)
    }

    fn owner_of(&self, axis: TableAxis, place: (usize, usize)) -> (usize, usize) {
        let (row, column) = axis.turned(place);
        axis.turned(self.owner(row, column))
    }
}

const TABLE_SIZE: EditError =
    EditError::Invalid("a table must have 1 to 1000 rows and 1 to 1000 columns");

impl Tx<'_> {
    fn table_at(&self, id: ShapeId) -> Result<(Place, &Shape, &Table), EditError> {
        let mut shapes = self.presentation().shapes();
        let found = shapes.find(|(_, shape)| shape.id == id);
        let (slide, shape) = found.ok_or(EditError::ShapeNotFound(id))?;
        let ShapeKind::Table(table) = &shape.kind else {
            return Err(EditError::WrongShapeKind(id, "table"));
        };
        let place = Place {
            slide: slide.id,
            shape: id,
        };
        Ok((place, shape, table))
    }

    /// Puts `count` rows or columns in a table, the first of them at `at`.
    /// They are empty, look like the one at `like`, and make the table that
    /// much higher or wider. A merged cell that they are put into is over
    /// them too.
    pub fn insert_table_lines(
        &mut self,
        id: ShapeId,
        axis: TableAxis,
        at: usize,
        count: usize,
        like: usize,
    ) -> Result<(), EditError> {
        let (place, _, table) = self.table_at(id)?;
        if at > table.count(axis) {
            return Err(EditError::InvalidIndex(at));
        }
        if table.count(axis) + count > MAX_TABLE_SIZE {
            return Err(TABLE_SIZE);
        }
        let line = table.like(axis, like, at);
        let line = line.ok_or(EditError::InvalidIndex(like))?;
        for at in at..at + count {
            let change = self.table_at(id)?.2.insertion(axis, at, line.clone());
            self.push(place.line(change))?;
        }
        self.grow_table(id, axis, line.size * count as i64)
    }

    /// Takes rows or columns out of a table, which gets that much lower or
    /// narrower. A merged cell that starts in them and goes on after them
    /// keeps what it holds.
    pub fn delete_table_lines(
        &mut self,
        id: ShapeId,
        axis: TableAxis,
        lines: Range<usize>,
    ) -> Result<(), EditError> {
        let (place, _, table) = self.table_at(id)?;
        if lines.end > table.count(axis) {
            return Err(EditError::InvalidIndex(lines.end));
        }
        if lines.len() == table.count(axis) {
            return Err(TABLE_SIZE);
        }
        let mut size = 0;
        self.update_shape(id, |shape| {
            let ShapeKind::Table(table) = &mut shape.kind else {
                return;
            };
            for at in lines.clone() {
                size += table.line(axis, at).map_or(0, |line| line.size);
                for across in 0..table.count(axis.other()) {
                    let Some(cell) = table.cell_of_mut(axis, (at, across)) else {
                        continue;
                    };
                    let (along, span) = axis.span(cell);
                    axis.set_span(cell, (1, span));
                    let goes_on = (at + along as usize).saturating_sub(lines.end);
                    if goes_on > 0 {
                        let mut kept = cell.clone();
                        axis.set_span(&mut kept, (goes_on as u32, span));
                        if let Some(cell) = table.cell_of_mut(axis, (lines.end, across)) {
                            *cell = kept;
                        }
                    }
                }
            }
        })?;
        for at in lines.rev() {
            let change = self.table_at(id)?.2.removal(axis, at);
            self.push(place.line(change.ok_or(EditError::InvalidIndex(at))?))?;
        }
        self.grow_table(id, axis, -size)
    }

    fn grow_table(&mut self, id: ShapeId, axis: TableAxis, by: i64) -> Result<(), EditError> {
        self.update_shape(id, |shape| {
            let side = match axis {
                TableAxis::Rows => &mut shape.frame.height,
                TableAxis::Columns => &mut shape.frame.width,
            };
            *side = (*side + by).max(0);
        })
    }
}

impl Transaction {
    /// Where a cell of a table is after this, by its row and column. `None`
    /// if it is not there any more.
    pub fn cell_after(&self, table: ShapeId, cell: (usize, usize)) -> Option<(usize, usize)> {
        let mut steps = self.steps.iter();
        steps.try_fold(cell, |cell, step| match step {
            Step::Line { shape, change, .. } if *shape == table => change.moved(cell),
            Step::SetShape { shape, change, .. } if *shape == table => match &change.new {
                ShapeAttribute::Kind(kind) => match &**kind {
                    ShapeKind::Table(table) => table.cell(cell.0, cell.1).map(|_| cell),
                    _ => None,
                },
                _ => Some(cell),
            },
            _ => Some(cell),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Frame, History, Layout, Origin, Presentation, RequestId, RequestState, RunFormat, TextBody,
        TextRun,
    };
    use TableAxis::{Columns, Rows};

    fn edit(
        pres: &mut Presentation,
        f: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    ) -> Transaction {
        pres.edit(Origin::User, f).unwrap().1
    }

    /// A table of `rows` by `columns` that says `11` in its first cell, `12`
    /// in the next and so on, with cells merged: each by its row and column
    /// and how many rows and columns it is over.
    fn deck(
        rows: usize,
        columns: usize,
        merged: &[(usize, usize, u32, u32)],
    ) -> (Presentation, ShapeId) {
        let mut pres = Presentation::new();
        let mut id = ShapeId(0);
        edit(&mut pres, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            let frame = Frame::new(0, 0, 100 * columns as i64, 10 * rows as i64);
            id = tx.add_table(slide, rows, columns, frame)?;
            tx.update_shape(id, |shape| {
                let ShapeKind::Table(table) = &mut shape.kind else {
                    return;
                };
                for (r, row) in table.rows.iter_mut().enumerate() {
                    for (c, cell) in row.cells.iter_mut().enumerate() {
                        cell.text = TextBody::from_text(&format!("{}{}", r + 1, c + 1));
                    }
                }
                for (r, c, down, across) in merged {
                    let cell = &mut table.rows[*r].cells[*c];
                    (cell.row_span, cell.column_span) = (*down, *across);
                }
            })
        });
        (pres, id)
    }

    fn table(pres: &Presentation, id: ShapeId) -> &Table {
        match &pres.shape(id).unwrap().kind {
            ShapeKind::Table(table) => table,
            _ => panic!("no table"),
        }
    }

    /// What the cells say, and over how many rows and columns the merged
    /// ones are. Covered ones are a dot.
    fn grid(pres: &Presentation, id: ShapeId) -> Vec<String> {
        pres.check().unwrap();
        let table = table(pres, id);
        let covered = table.covered();
        let rows = table.rows.iter().zip(&covered).map(|(row, covered)| {
            let cells = row.cells.iter().zip(covered).map(|(cell, covered)| {
                let text = match cell.text.plain_text() {
                    text if text.is_empty() => "_".to_owned(),
                    text => text,
                };
                match (covered, cell.row_span, cell.column_span) {
                    (true, ..) => ".".to_owned(),
                    (_, 1, 1) => text,
                    (_, down, across) => format!("{text}[{down}x{across}]"),
                }
            });
            cells.collect::<Vec<_>>().join(" ")
        });
        rows.collect()
    }

    /// Two make an edit each to the same table: what comes of it, whichever
    /// is first.
    fn both(
        start: &Presentation,
        id: ShapeId,
        a: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
        b: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    ) -> Vec<String> {
        let (mut one, mut two) = (start.clone(), start.clone());
        let (a, b) = (edit(&mut one, a), edit(&mut two, b));
        let priority = Priority {
            left: Side::A,
            wins: Side::A,
        };
        let (a_after, b_after) = a.meet(&b, priority);
        one.apply(&b_after).unwrap();
        two.apply(&a_after).unwrap();
        assert!(one == two);
        grid(&one, id)
    }

    #[test]
    fn lines_are_put_in_and_taken_out() {
        let (start, id) = deck(3, 3, &[(1, 0, 2, 2)]);
        assert_eq!(grid(&start, id), ["11 12 13", "21[2x2] . 23", ". . 33"]);
        type Edit = fn(&mut Tx<'_>, ShapeId) -> Result<(), EditError>;
        let edits: [(Edit, &[&str], (i64, i64)); 8] = [
            (
                |tx, id| tx.insert_table_lines(id, Rows, 1, 2, 0),
                &["11 12 13", "_ _ _", "_ _ _", "21[2x2] . 23", ". . 33"],
                (300, 50),
            ),
            // In a merged cell, and one that looks like it after it.
            (
                |tx, id| tx.insert_table_lines(id, Rows, 2, 1, 1),
                &["11 12 13", "21[3x2] . 23", ". . _", ". . 33"],
                (300, 40),
            ),
            (
                |tx, id| tx.insert_table_lines(id, Rows, 3, 1, 1),
                &["11 12 13", "21[2x2] . 23", ". . 33", "_[1x2] . _"],
                (300, 40),
            ),
            (
                |tx, id| tx.insert_table_lines(id, Columns, 1, 1, 0),
                &["11 _ 12 13", "21[2x3] . . 23", ". . . 33"],
                (400, 30),
            ),
            (
                |tx, id| tx.insert_table_lines(id, Columns, 0, 1, 0),
                &["_ 11 12 13", "_[2x1] 21[2x2] . 23", ". . . 33"],
                (400, 30),
            ),
            (
                |tx, id| tx.delete_table_lines(id, Rows, 2..3),
                &["11 12 13", "21[1x2] . 23"],
                (300, 20),
            ),
            // The first row of a merged cell goes, and not what it says.
            (
                |tx, id| tx.delete_table_lines(id, Rows, 0..2),
                &["21[1x2] . 33"],
                (300, 10),
            ),
            (
                |tx, id| tx.delete_table_lines(id, Columns, 0..1),
                &["12 13", "21[2x1] 23", ". 33"],
                (200, 30),
            ),
        ];
        for (make, after, size) in edits {
            let mut pres = start.clone();
            let made = edit(&mut pres, |tx| make(tx, id));
            assert_eq!(grid(&pres, id), after);
            let frame = pres.shape(id).unwrap().frame;
            assert_eq!((frame.width, frame.height), size);
            let is_whole = |step: &Step| {
                let Step::SetShape { change, .. } = step else {
                    return false;
                };
                matches!(change.new, ShapeAttribute::Kind(_))
            };
            assert!(!made.steps.iter().any(is_whole));
            let made_it = pres.clone();
            pres.apply(&made.inverted()).unwrap();
            assert!(pres == start);
            pres.apply(&made).unwrap();
            assert!(pres == made_it);
        }

        let mut pres = start.clone();
        let mut refused = |f: Edit| pres.edit(Origin::User, |tx| f(tx, id)).unwrap_err();
        assert_eq!(
            refused(|tx, id| tx.delete_table_lines(id, Rows, 0..3)),
            TABLE_SIZE
        );
        assert_eq!(
            refused(|tx, id| tx.insert_table_lines(id, Rows, 0, 998, 0)),
            TABLE_SIZE
        );
        assert_eq!(
            refused(|tx, id| tx.insert_table_lines(id, Rows, 4, 1, 0)),
            EditError::InvalidIndex(4)
        );
        assert!(pres == start);
    }

    #[test]
    fn a_new_line_looks_like_the_one_beside_it() {
        let (mut pres, id) = deck(2, 2, &[]);
        let green = crate::Color::rgb(0, 200, 0);
        edit(&mut pres, |tx| {
            tx.update_cell(id, 1, 0, |cell| {
                cell.fill = Some(green.into());
                cell.text.paragraphs[0].level = 1;
                cell.text.paragraphs[0].runs = vec![TextRun {
                    format: RunFormat {
                        bold: Some(true),
                        ..RunFormat::default()
                    },
                    ..TextRun::new("粗")
                }];
            })?;
            tx.insert_table_lines(id, Rows, 1, 1, 1)
        });
        let cell = table(&pres, id).cell(1, 0).unwrap();
        assert_eq!(cell.fill, Some(green.into()));
        assert_eq!(cell.text.paragraphs[0].level, 1);
        assert!(cell.text.is_empty());
    }

    #[test]
    fn who_changes_a_table_together_finds_all_of_it() {
        let (start, id) = deck(3, 3, &[]);
        let type_in =
            |r, c, text: &'static str| move |tx: &mut Tx<'_>| tx.set_cell_text(id, r, c, text);
        // Rows above, and letters below them.
        assert_eq!(
            both(
                &start,
                id,
                |tx| tx.insert_table_lines(id, Rows, 1, 1, 0),
                type_in(1, 1, "x")
            ),
            ["11 12 13", "_ _ _", "21 x 23", "31 32 33"]
        );
        // What is typed in a row that goes, goes.
        assert_eq!(
            both(
                &start,
                id,
                |tx| tx.delete_table_lines(id, Rows, 1..2),
                type_in(1, 1, "x")
            ),
            ["11 12 13", "31 32 33"]
        );
        // A row and columns, and rows at one place.
        assert_eq!(
            both(
                &start,
                id,
                |tx| tx.insert_table_lines(id, Rows, 1, 1, 0),
                |tx| {
                    tx.delete_table_lines(id, Columns, 1..2)?;
                    tx.insert_table_lines(id, Columns, 0, 1, 0)?;
                    tx.set_cell_text(id, 1, 0, "new")
                }
            ),
            ["_ 11 13", "_ _ _", "new 21 23", "_ 31 33"]
        );
        let row = |text: &'static str| {
            move |tx: &mut Tx<'_>| {
                tx.insert_table_lines(id, Rows, 3, 1, 0)?;
                tx.set_cell_text(id, 3, 0, text)
            }
        };
        assert_eq!(
            both(&start, id, row("a"), row("b")),
            ["11 12 13", "21 22 23", "31 32 33", "a _ _", "b _ _"]
        );
        // A row put in cells that are merged meanwhile is one of them.
        let merge = |r: usize, c: usize, down: u32, across: u32| {
            move |tx: &mut Tx<'_>| {
                tx.update_cell(id, r, c, |cell| {
                    (cell.row_span, cell.column_span) = (down, across);
                })
            }
        };
        assert_eq!(
            both(
                &start,
                id,
                |tx| tx.insert_table_lines(id, Rows, 1, 1, 0),
                merge(0, 1, 2, 2)
            ),
            ["11 12[3x2] .", "_ . .", "21 . .", "31 32 33"]
        );
        // Cells are not merged into a row that goes: they say what they did.
        assert_eq!(
            both(
                &start,
                id,
                |tx| tx.delete_table_lines(id, Rows, 0..1),
                merge(0, 1, 2, 1)
            ),
            ["21 22 23", "31 32 33"]
        );
        // One line stays, whoever wins.
        let (small, id) = deck(2, 1, &[]);
        assert_eq!(
            both(
                &small,
                id,
                |tx| tx.delete_table_lines(id, Rows, 0..1),
                |tx| tx.delete_table_lines(id, Rows, 1..2)
            ),
            ["21"]
        );
    }

    /// Two merged cells that both come with their lines cannot both be over
    /// where these cross.
    #[test]
    fn merged_cells_of_a_new_row_and_a_new_column_do_not_cross() {
        let (start, id) = deck(4, 4, &[(0, 0, 1, 3), (1, 3, 3, 1)]);
        assert_eq!(
            both(
                &start,
                id,
                |tx| tx.insert_table_lines(id, Rows, 2, 1, 0),
                |tx| tx.insert_table_lines(id, Columns, 1, 1, 3)
            ),
            [
                "11[1x4] . . . 14",
                "21 _ 22 23 24[4x1]",
                "_[1x4] . . . .",
                "31 _ 32 33 .",
                "41 _ 42 43 ."
            ]
        );
    }

    /// A table that is given anew as a whole is changed where it differs.
    #[test]
    fn a_table_given_anew_is_changed_line_by_line() {
        let (start, id) = deck(4, 2, &[]);
        let anew = |change: fn(&mut Table)| {
            move |tx: &mut Tx<'_>| {
                tx.update_shape(id, |shape| {
                    if let ShapeKind::Table(table) = &mut shape.kind {
                        change(table);
                    }
                })
            }
        };
        let mut pres = start.clone();
        let made = edit(
            &mut pres,
            anew(|table| {
                table.rows.remove(2);
                table.rows.remove(0);
                table.rows[1].cells[0].text = TextBody::from_text("4!");
            }),
        );
        assert_eq!(grid(&pres, id), ["21 22", "4! 42"]);
        let lines = made.steps.iter().filter_map(|step| match step {
            Step::Line { change, .. } => Some((change.at, change.put_in)),
            _ => None,
        });
        assert_eq!(lines.collect::<Vec<_>>(), [(2, false), (0, false)]);
        assert_eq!(made.cell_after(id, (3, 1)), Some((1, 1)));
        assert_eq!(made.cell_after(id, (2, 1)), None);
        assert_eq!(made.inverted().cell_after(id, (1, 0)), Some((3, 0)));
        assert_eq!(
            both(
                &start,
                id,
                anew(|table| {
                    let row = table.rows[1].clone();
                    table.rows.insert(1, row);
                    for cell in &mut table.rows[1].cells {
                        cell.text = TextBody::default();
                    }
                }),
                |tx| tx.set_cell_text(id, 3, 1, "x")
            ),
            ["11 12", "_ _", "21 22", "31 32", "41 x"]
        );
        // What becomes another table altogether is so.
        let mut pres = start.clone();
        edit(&mut pres, anew(|table| *table = Table::new(2, 3, 9, 9)));
        assert_eq!(grid(&pres, id), ["_ _ _", "_ _ _"]);
    }

    /// Rows an assistant put in are taken back from under later edits, but
    /// not once someone wrote in them.
    #[test]
    fn a_request_is_taken_back_from_under_later_edits() {
        for (row, state) in [(3, RequestState::Ready), (1, RequestState::Covered)] {
            let (mut pres, id) = deck(3, 2, &[(1, 0, 2, 1)]);
            let mut history = History::default();
            let request = RequestId::new();
            let (_, made) = pres
                .edit(Origin::Ai, |tx| {
                    tx.insert_table_lines(id, Rows, 1, 1, 0)?;
                    tx.insert_table_lines(id, Columns, 1, 1, 0)
                })
                .unwrap();
            history.record_for(request, made);
            let made = edit(&mut pres, |tx| tx.set_cell_text(id, row, 2, "mine"));
            history.record(made);
            assert_eq!(history.request_state(request), state);
            let taken = history.take_back(request, &mut pres).unwrap();
            assert_eq!(taken.is_some(), state == RequestState::Ready);
            if taken.is_some() {
                assert_eq!(grid(&pres, id), ["11 12", "21[2x1] 22", ". mine"]);
            }
        }
    }
}
