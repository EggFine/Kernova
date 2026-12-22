//! The groups along one side of a table made by GROUPBY or PIVOTBY: a tree
//! with everything at its root and a level for each field.

use super::super::sort::in_order;
use crate::formula::functions::search::Key;
use crate::formula::value::{Array, Res};
use crate::{CellError, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

/// What stands for all the rows or columns together.
const TOTAL: &str = "总计";

/// The records with the same values in the first few fields.
#[derive(Debug, Default)]
pub(super) struct Group {
    /// How many fields it goes by; none for everything together.
    pub level: usize,
    pub parent: usize,
    /// The records in it, by their numbers.
    pub records: Vec<usize>,
    within: Vec<usize>,
}

/// How the arguments want one side laid out.
#[derive(Clone, Debug, Default)]
pub(super) struct Layout {
    /// How deep totals go, `None` if left out: 1 is the grand total, 2
    /// takes in the subtotals of the first field, and so on. Below zero they
    /// come before what they add up.
    pub depth: Option<i64>,
    /// Which columns to sort by, counted from 1, below zero for downwards.
    pub sort: Vec<i64>,
    /// Whether the fields stand on their own, not one inside the other.
    pub apart: bool,
}

#[derive(Debug)]
pub(super) struct Axis {
    fields: Option<Arc<Array>>,
    pub groups: Vec<Group>,
    /// For each record, the groups it is in, from everything down.
    paths: HashMap<usize, Vec<usize>>,
}

impl Axis {
    pub fn new(fields: Option<Arc<Array>>, records: &[usize]) -> Axis {
        let mut groups = vec![Group::default()];
        let mut known: HashMap<(usize, Key), usize> = HashMap::new();
        let mut paths = HashMap::with_capacity(records.len());
        let width = fields.as_ref().map_or(0, |fields| fields.cols());
        for &record in records {
            let mut path = vec![0];
            let mut parent = 0;
            groups[0].records.push(record);
            for field in 0..width {
                let key = fields
                    .as_ref()
                    .map_or(Key::Empty, |all| Key::new(all.get(record, field)));
                let group = *known.entry((parent, key)).or_insert_with(|| {
                    groups.push(Group {
                        level: field + 1,
                        parent,
                        ..Group::default()
                    });
                    let group = groups.len() - 1;
                    groups[parent].within.push(group);
                    group
                });
                groups[group].records.push(record);
                path.push(group);
                parent = group;
            }
            paths.insert(record, path);
        }
        Axis {
            fields,
            groups,
            paths,
        }
    }

    /// How many fields there are.
    pub fn width(&self) -> usize {
        self.fields.as_ref().map_or(0, |fields| fields.cols())
    }

    /// Some of the records by the groups they are in, at every level.
    pub fn split(&self, records: &[usize]) -> HashMap<usize, Vec<usize>> {
        let mut split: HashMap<usize, Vec<usize>> = HashMap::new();
        for record in records {
            for &group in self.paths.get(record).into_iter().flatten() {
                split.entry(group).or_default().push(*record);
            }
        }
        split
    }

    fn label(&self, group: usize, field: usize) -> Value {
        match (&self.fields, self.groups[group].records.first()) {
            (Some(fields), Some(&record)) => fields.get(record, field).clone(),
            _ => Value::Empty,
        }
    }

    /// What stands before a row, or above a column.
    pub fn labels(&self, group: usize) -> Vec<Value> {
        let level = self.groups[group].level;
        (0..self.width())
            .map(|field| {
                if field < level {
                    self.label(group, field)
                } else if group == 0 && field == 0 {
                    Value::Text(TOTAL.to_owned())
                } else {
                    Value::Text(String::new())
                }
            })
            .collect()
    }

    /// The groups to show, in their order. `measures` are what each group
    /// comes to for the columns that are sorted by and are no fields.
    pub fn shown(
        &self,
        layout: &Layout,
        measures: &HashMap<(usize, usize), Value>,
    ) -> Res<Vec<usize>> {
        let width = self.width();
        let by_measure = layout
            .sort
            .iter()
            .any(|by| by.unsigned_abs() as usize > width);
        let depth = layout.depth.unwrap_or({
            // Groups sorted by their sums show them.
            if width > 1 && by_measure && !layout.apart {
                2
            } else {
                1
            }
        });
        let deepest = if layout.apart { 1 } else { width.max(1) };
        if depth.unsigned_abs() as usize > deepest {
            return Err(CellError::Value);
        }
        let compare = |a: usize, b: usize| self.compare(layout, measures, a, b);
        if !layout.apart {
            return Ok(self.nested(depth, compare));
        }
        let mut shown: Vec<usize> = (0..self.groups.len())
            .filter(|&group| self.groups[group].level == width)
            .collect();
        shown.sort_by(|&a, &b| compare(a, b));
        match depth {
            1 if width > 0 => shown.push(0),
            -1 if width > 0 => shown.insert(0, 0),
            _ => {}
        }
        Ok(shown)
    }

    /// The groups of each group together, with the totals asked for before
    /// or after them.
    fn nested(&self, depth: i64, compare: impl Fn(usize, usize) -> Ordering) -> Vec<usize> {
        let mut shown = Vec::new();
        // What is still to be shown, the next one last, and whether the
        // groups in it have been.
        let mut left = vec![(0, false)];
        while let Some((group, done)) = left.pop() {
            let Group { level, within, .. } = &self.groups[group];
            if done || *level == self.width() {
                shown.push(group);
                continue;
            }
            if (*level as u64) < depth.unsigned_abs() {
                if depth < 0 {
                    shown.push(group);
                } else {
                    left.push((group, true));
                }
            }
            let mut within = within.clone();
            within.sort_by(|&a, &b| compare(a, b));
            left.extend(within.into_iter().rev().map(|group| (group, false)));
        }
        shown
    }

    /// Which of two groups comes first: by the columns asked for, and by
    /// the fields upwards after that.
    fn compare(
        &self,
        layout: &Layout,
        measures: &HashMap<(usize, usize), Value>,
        a: usize,
        b: usize,
    ) -> Ordering {
        let width = self.width();
        let by_field = |field: usize, down: bool| {
            if field < self.groups[a].level.min(self.groups[b].level) {
                in_order(&self.label(a, field), &self.label(b, field), down)
            } else {
                Ordering::Equal
            }
        };
        let asked = layout.sort.iter().map(|by| {
            let (column, down) = (by.unsigned_abs() as usize - 1, *by < 0);
            if column < width {
                return by_field(column, down);
            }
            match (measures.get(&(a, column)), measures.get(&(b, column))) {
                (Some(x), Some(y)) => in_order(x, y, down),
                _ => Ordering::Equal,
            }
        });
        asked
            .chain((0..width).map(|field| by_field(field, false)))
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    }
}
