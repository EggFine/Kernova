//! GROUPBY and PIVOTBY.

mod axis;

use super::sort::is_wanted;
use super::{Lines, choice, given, opt_int};
use crate::formula::eval::Calc;
use crate::formula::value::{Array, Lambda, MAX_ARRAY, Res, Stack, Val, to_number};
use crate::{CellError, Value};
use axis::{Axis, Layout};
use std::collections::HashMap;
use std::sync::Arc;

/// The arguments of GROUPBY and PIVOTBY by what they mean.
struct Asked<'a> {
    rows: Option<&'a Val>,
    cols: Option<&'a Val>,
    values: &'a Val,
    function: &'a Val,
    headers: Option<i8>,
    row_layout: Layout,
    col_layout: Layout,
    filter: Option<&'a Val>,
    relative: i8,
}

pub(super) fn group_by(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    if !given(args, 0) {
        return Err(CellError::Value);
    }
    let mut row_layout = layout(calc, args, 4)?;
    row_layout.apart = choice(args, 7, 0, (0, 1))? == 1;
    let asked = Asked {
        rows: Some(&args[0]),
        cols: None,
        values: &args[1],
        function: &args[2],
        headers: headers(args, 3)?,
        row_layout,
        col_layout: Layout::default(),
        filter: args.get(6).filter(|val| !val.is_missing()),
        relative: 2,
    };
    report(calc, &asked)
}

pub(super) fn pivot_by(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let fields = |i: usize| given(args, i).then(|| &args[i]);
    if fields(0).is_none() && fields(1).is_none() {
        return Err(CellError::Value);
    }
    let asked = Asked {
        rows: fields(0),
        cols: fields(1),
        values: &args[2],
        function: &args[3],
        headers: headers(args, 4)?,
        row_layout: layout(calc, args, 5)?,
        col_layout: layout(calc, args, 7)?,
        filter: args.get(9).filter(|val| !val.is_missing()),
        relative: choice(args, 10, 0, (0, 4))?,
    };
    report(calc, &asked)
}

fn headers(args: &[Val], i: usize) -> Res<Option<i8>> {
    given(args, i)
        .then(|| choice(args, i, 0, (0, 3)))
        .transpose()
}

/// How deep totals go and what is sorted by, from two arguments side by
/// side.
fn layout(calc: &mut Calc, args: &[Val], i: usize) -> Res<Layout> {
    let depth = opt_int(args, i)?.map(|depth| depth as i64);
    let mut sort = Vec::new();
    if given(args, i + 1) {
        let by = calc.array(&args[i + 1])?;
        if by.len() > 1024 || by.rows() > 1 && by.cols() > 1 {
            return Err(CellError::Value);
        }
        for column in by.values() {
            sort.push(to_number(column)? as i64);
        }
    }
    Ok(Layout {
        depth,
        sort,
        apart: false,
    })
}

/// The functions to sum up by, with what stands for them in the table.
struct Functions {
    all: Vec<(Val, Value)>,
    /// One below the other, not side by side.
    down: bool,
    /// Whether what stands for them is shown.
    named: bool,
}

impl Functions {
    fn new(val: &Val) -> Res<Functions> {
        match val {
            Val::Lambda(lambda) => Ok(Functions {
                all: vec![(val.clone(), name(lambda))],
                down: false,
                named: false,
            }),
            Val::Stack(stack) => Functions::of_stack(stack),
            Val::V(Value::Error(error)) => Err(*error),
            _ => Err(CellError::Value),
        }
    }

    fn of_stack(stack: &Stack) -> Res<Functions> {
        let function = |val: &Val| matches!(val, Val::Lambda(_));
        // Functions in a row, or a second row with what to call them; the
        // same goes for a column.
        let in_row = (0..stack.cols).all(|c| function(stack.get(0, c)));
        let in_col = (0..stack.rows).all(|r| function(stack.get(r, 0)));
        let (down, count, lines) = if in_row && stack.rows <= 2 && !(in_col && stack.rows == 2) {
            (false, stack.cols, stack.rows)
        } else if in_col && stack.cols <= 2 && !(in_row && stack.cols == 2) {
            (true, stack.rows, stack.cols)
        } else {
            return Err(CellError::Value);
        };
        let at = |line: usize, i: usize| {
            if down {
                stack.get(i, line)
            } else {
                stack.get(line, i)
            }
        };
        let mut all = Vec::with_capacity(count);
        for i in 0..count {
            let function = at(0, i);
            let label = match (function, lines) {
                (_, 2) => match at(1, i) {
                    Val::V(value) => value.clone(),
                    _ => return Err(CellError::Value),
                },
                (Val::Lambda(lambda), _) => name(lambda),
                _ => return Err(CellError::Value),
            };
            all.push((function.clone(), label));
        }
        Ok(Functions {
            all,
            down,
            named: true,
        })
    }
}

/// What Excel calls a function in the table.
fn name(lambda: &Lambda) -> Value {
    Value::Text(match lambda {
        Lambda::Built(func) => func.name.to_owned(),
        Lambda::Made { .. } => "CUSTOM".to_owned(),
    })
}

/// Whether a function is also given what its values are a part of, as
/// PERCENTOF is.
fn takes_whole(function: &Val) -> bool {
    match function {
        Val::Lambda(lambda) => match &**lambda {
            Lambda::Built(func) => !func.takes(1) && func.takes(2),
            Lambda::Made { params, .. } => params.len() >= 2,
        },
        _ => false,
    }
}

/// The table being made: what goes in, and its two sides.
struct Table {
    values: Vec<Arc<Array>>,
    /// The record that stands for all those past the ones looked at one by
    /// one, and how many they are.
    alike: Option<(usize, usize)>,
    rows: Axis,
    cols: Axis,
    functions: Functions,
    /// What stands in each column under a heading: a function and a column
    /// of the values, by their numbers.
    measures: Vec<(usize, usize)>,
    relative: i8,
    /// The records of some rows by their columns.
    splits: HashMap<usize, HashMap<usize, Vec<usize>>>,
    /// The values of the groups that others are a part of.
    wholes: HashMap<(usize, usize, usize), Val>,
}

impl Table {
    /// Forgets what was worked out for other rows, but for the one that
    /// sums up this one and the one that sums up all.
    fn turn_to(&mut self, row: usize) {
        let keep = [0, self.rows.groups[row].parent, row];
        self.splits.retain(|row, _| keep.contains(row));
        self.wholes.retain(|(row, ..), _| keep.contains(row));
    }

    /// The values of the records in both a row and a column.
    fn part(&mut self, row: usize, col: usize, value: usize) -> Res<Option<Val>> {
        let split = self
            .splits
            .entry(row)
            .or_insert_with(|| self.cols.split(&self.rows.groups[row].records));
        let mut lines = Lines::all(Vec::new());
        for &record in split.get(&col).into_iter().flatten() {
            match self.alike {
                Some((alike, count)) if alike == record => lines.tail = count,
                _ => lines.at.push(record),
            }
        }
        if lines.at.is_empty() && lines.tail == 0 {
            return Ok(None);
        }
        lines.of(&self.values[value]).map(|part| Some(part.into()))
    }

    /// What the values of a row and a column are a part of.
    fn whole(&mut self, row: usize, col: usize, value: usize) -> Res<Val> {
        let (row, col) = match self.relative {
            0 => (0, col),
            1 => (row, 0),
            2 => (0, 0),
            3 => (row, self.cols.groups[col].parent),
            _ => (self.rows.groups[row].parent, col),
        };
        if let Some(whole) = self.wholes.get(&(row, col, value)) {
            return Ok(whole.clone());
        }
        let whole = self.part(row, col, value)?.unwrap_or(Val::Missing);
        self.wholes.insert((row, col, value), whole.clone());
        Ok(whole)
    }

    /// What a function makes of the values of a row and a column; empty
    /// text where there are none.
    fn sum(
        &mut self,
        calc: &mut Calc,
        (row, col): (usize, usize),
        (function, value): (usize, usize),
    ) -> Value {
        let part = match self.part(row, col, value) {
            Ok(Some(part)) => part,
            Ok(None) => return Value::Text(String::new()),
            Err(error) => return Value::Error(error),
        };
        let mut args = vec![part];
        let function = self.functions.all[function].0.clone();
        if takes_whole(&function) {
            match self.whole(row, col, value) {
                Ok(whole) => args.push(whole),
                Err(error) => return Value::Error(error),
            }
        }
        // Each place holds one value.
        match calc.apply(&function, args) {
            Val::V(value) => value,
            Val::Missing => Value::Empty,
            other => match calc.array(&other) {
                Ok(array) if array.len() == 1 => array.get(0, 0).clone(),
                Ok(_) => Value::Error(CellError::Calc),
                Err(error) => Value::Error(error),
            },
        }
    }

    /// What the groups of a side come to in the columns it is sorted by.
    fn sorted_by(
        &mut self,
        calc: &mut Calc,
        layout: &Layout,
        rows: bool,
    ) -> Res<HashMap<(usize, usize), Value>> {
        let axis = if rows { &self.rows } else { &self.cols };
        let (width, groups) = (axis.width(), axis.groups.len());
        let mut sums = HashMap::new();
        for by in &layout.sort {
            let column = by.unsigned_abs() as usize;
            if column == 0 || column > width + self.measures.len() {
                return Err(CellError::Value);
            }
            if column <= width {
                continue;
            }
            // Only fields can be sorted by together.
            if layout.sort.len() > 1 {
                return Err(CellError::Value);
            }
            let measure = self.measures[column - 1 - width];
            for group in 0..groups {
                let at = if rows { (group, 0) } else { (0, group) };
                self.turn_to(at.0);
                sums.insert((group, column - 1), self.sum(calc, at, measure));
            }
        }
        Ok(sums)
    }
}

/// Which function goes with which column of values.
fn measures(functions: &Functions, values: usize) -> Res<Vec<(usize, usize)>> {
    let count = functions.all.len();
    if functions.down || count == 1 {
        Ok((0..values).map(|value| (0, value)).collect())
    } else if values == 1 {
        Ok((0..count).map(|function| (function, 0)).collect())
    } else if values == count {
        Ok((0..count).map(|i| (i, i)).collect())
    } else {
        Err(CellError::Value)
    }
}

/// The names of fields, for a table that shows them.
struct Names {
    rows: Vec<Value>,
    cols: Vec<Value>,
    values: Vec<Value>,
}

fn names(of: Option<&Arc<Array>>, from_data: bool, made: &str) -> Vec<Value> {
    let width = of.map_or(0, |fields| fields.cols());
    (0..width)
        .map(|i| match of {
            Some(fields) if from_data => fields.get(0, i).clone(),
            _ => Value::Text(format!("{made} {}", i + 1)),
        })
        .collect()
}

fn report(calc: &mut Calc, asked: &Asked) -> Res<Array> {
    let functions = Functions::new(asked.function)?;
    let values = calc.array(asked.values)?;
    let mut fields = |val: Option<&Val>| -> Res<Option<Arc<Array>>> {
        let Some(val) = val else {
            return Ok(None);
        };
        let array = calc.array(val)?;
        if array.rows() == values.rows() {
            Ok(Some(array))
        } else {
            Err(CellError::Value)
        }
    };
    let (rows, cols) = (fields(asked.rows)?, fields(asked.cols)?);
    let filter = fields(asked.filter)?;
    if filter.as_ref().is_some_and(|filter| filter.cols() != 1) {
        return Err(CellError::Value);
    }

    // Excel takes text above a number for a heading.
    let seems =
        matches!(values.get(0, 0), Value::Text(_)) && matches!(values.get(1, 0), Value::Number(_));
    let has_names = asked.headers.map_or(seems, |headers| headers % 2 == 1);
    let shows_names = match asked.headers {
        None => has_names && functions.named,
        Some(headers) => headers >= 2,
    };
    let shown_names = shows_names.then(|| Names {
        rows: names(rows.as_ref(), has_names, "行字段"),
        cols: names(cols.as_ref(), has_names, "列字段"),
        values: names(Some(&values), has_names, "值"),
    });

    let all = [Some(&values), rows.as_ref(), cols.as_ref(), filter.as_ref()];
    let held = all.into_iter().flatten().map(|array| array.held().0).max();
    let held = held.unwrap_or(0);
    let past = values.rows() - held;
    let mut records = Vec::new();
    for record in usize::from(has_names)..held + usize::from(past > 0) {
        let wanted = match &filter {
            Some(filter) => is_wanted(filter.get(record, 0))?,
            None => true,
        };
        if wanted {
            records.push(record);
        }
    }
    if records.is_empty() {
        return Err(CellError::Calc);
    }

    let mut table = Table {
        measures: measures(&functions, values.cols())?,
        values: (0..values.cols())
            .map(|col| Arc::new(values.col_at(col)))
            .collect(),
        alike: (past > 0).then_some((held, past)),
        rows: Axis::new(rows, &records),
        cols: Axis::new(cols, &records),
        functions,
        relative: asked.relative,
        splits: HashMap::new(),
        wholes: HashMap::new(),
    };
    let sums = table.sorted_by(calc, &asked.row_layout, true)?;
    let rows = table.rows.shown(&asked.row_layout, &sums)?;
    let sums = table.sorted_by(calc, &asked.col_layout, false)?;
    let cols = table.cols.shown(&asked.col_layout, &sums)?;
    written(calc, table, &rows, &cols, shown_names.as_ref())
}

/// The table with its headings.
fn written(
    calc: &mut Calc,
    mut table: Table,
    rows: &[usize],
    cols: &[usize],
    names: Option<&Names>,
) -> Res<Array> {
    let below = if table.functions.down {
        table.functions.all.len()
    } else {
        1
    };
    let before = table.rows.width() + usize::from(table.functions.down);
    let width = before + cols.len() * table.measures.len();
    if rows.len() as u64 * below as u64 * width as u64 > MAX_ARRAY {
        return Err(CellError::Num);
    }
    let mut lines = headings(&table, cols, names, before);
    for &row in rows {
        table.turn_to(row);
        for function in 0..below {
            if calc.stopped() {
                return Err(CellError::Calc);
            }
            let mut line = table.rows.labels(row);
            if table.functions.down {
                line.push(table.functions.all[function].1.clone());
            }
            for &col in cols {
                for i in 0..table.measures.len() {
                    let (across, value) = table.measures[i];
                    let measure = (across.max(function), value);
                    line.push(table.sum(calc, (row, col), measure));
                }
            }
            lines.push(line);
        }
    }
    Array::from_rows(lines)
}

/// The rows above the sums.
fn headings(
    table: &Table,
    cols: &[usize],
    names: Option<&Names>,
    before: usize,
) -> Vec<Vec<Value>> {
    let blank = || Value::Text(String::new());
    let measures = &table.measures;
    let mut lines = Vec::new();
    // A row that says something of each column of sums.
    let line = |what: &dyn Fn((usize, usize)) -> Value| {
        let mut line = vec![blank(); before];
        for _ in cols {
            line.extend(measures.iter().map(|&measure| what(measure)));
        }
        line
    };
    if let Some(names) = names.filter(|names| !names.cols.is_empty()) {
        let mut first = line(&|_| blank());
        for (place, name) in first[before..].iter_mut().zip(&names.cols) {
            *place = name.clone();
        }
        lines.push(first);
    }
    let labels: Vec<Vec<Value>> = cols.iter().map(|&col| table.cols.labels(col)).collect();
    for field in 0..table.cols.width() {
        let mut keys = vec![blank(); before];
        for labels in &labels {
            keys.extend(measures.iter().map(|_| labels[field].clone()));
        }
        lines.push(keys);
    }
    if table.functions.named && !table.functions.down {
        lines.push(line(&|(function, _)| {
            table.functions.all[function].1.clone()
        }));
    }
    if let Some(names) = names {
        let mut last = line(&|(_, value)| names.values[value].clone());
        for (place, name) in last.iter_mut().zip(&names.rows) {
            *place = name.clone();
        }
        lines.push(last);
    }
    lines
}
