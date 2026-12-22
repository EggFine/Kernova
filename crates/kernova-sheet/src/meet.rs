//! Changes made at the same time, one after the other.
//!
//! Two edits of the same workbook that did not know of each other each say
//! what to do to the workbook as it was. [`meet`] tells each in terms of the
//! workbook the other leaves, so that both can be made in either order and
//! lead to the same: it is what undoing an earlier change under later ones
//! needs, and people editing together. Documents do the same, see
//! `kernova-document`.
//!
//! Where the two touch the same thing:
//!
//! - content and style of one cell are two things; of one of them,
//!   [`Priority::wins`] stays;
//! - what is set in rows that go, or where a cut lands, goes with them;
//! - a formula follows what the other did to where things are, and points to
//!   `#REF!` where that is gone;
//! - rows put in at one place: [`Priority::left`] goes first, and rows put
//!   in among rows that go stay;
//! - what is set in lines that are sorted goes with its line;
//! - two merged ranges that overlap: [`Priority::wins`] stays;
//! - a sort or a cut that no longer makes sense, such as when rows are taken
//!   out of its middle, does not take place at all: see [`Clash`].

use crate::formula::offset_text;
use crate::rearrange::{Follow, Rearrange, Reworded, Traced};
use crate::settings::SheetSetting;
use crate::step::{CellChange, ContentChange, SheetList, Step, push_joined, same_content};
use crate::trail::{Change, intersection};
use crate::{
    CellContent, CellRange, CellRef, CellStyle, DefinedName, Sheet, SheetId, StyleId, Transaction,
    same_sheet_name,
};
use kernova_document::{Metadata, Priority, Side};
use kernova_theme::Theme;
use std::collections::HashMap;

/// Two edits that cannot both be made: which one is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clash {
    Loses(Side),
    /// The one that does not have [`Priority::wins`].
    Loser,
}

/// Two edits that met: each as it is after the other.
#[derive(Clone, Debug, Default)]
pub(crate) struct Met {
    pub a: Vec<Step>,
    pub b: Vec<Step>,
    /// Whether something the first did does not hold after the second, and
    /// the other way round.
    pub lost: (bool, bool),
}

fn other(side: Side) -> Side {
    match side {
        Side::A => Side::B,
        Side::B => Side::A,
    }
}

fn swapped(priority: Priority) -> Priority {
    Priority {
        left: other(priority.left),
        wins: other(priority.wins),
    }
}

impl Clash {
    fn swapped(self) -> Clash {
        match self {
            Clash::Loses(side) => Clash::Loses(other(side)),
            Clash::Loser => Clash::Loser,
        }
    }
}

impl Met {
    fn both(a: Step, b: Step) -> Met {
        Met {
            a: vec![a],
            b: vec![b],
            lost: (false, false),
        }
    }

    fn swapped(self) -> Met {
        Met {
            a: self.b,
            b: self.a,
            lost: (self.lost.1, self.lost.0),
        }
    }
}

type Result<T = Met> = std::result::Result<T, Clash>;

impl Transaction {
    /// This transaction and another, both made to the same workbook without
    /// knowing of each other, each as it is after the other. Applying either
    /// one and then what this gives for the other leads to the same
    /// workbook, once it is settled.
    pub fn meet(&self, other: &Transaction, priority: Priority) -> (Transaction, Transaction) {
        let (a, b) = match meet(&self.steps, &other.steps, priority) {
            Ok(met) => (met.a, met.b),
            Err(clash) => {
                // One of the two is as if it had never been made.
                let gone = |one: &Transaction, stays: &Transaction| {
                    let mut steps = one.inverted().steps;
                    steps.extend(stays.steps.iter().cloned());
                    steps
                };
                match loser(clash, priority) {
                    Side::A => (Vec::new(), gone(self, other)),
                    Side::B => (gone(other, self), Vec::new()),
                }
            }
        };
        let with = |one: &Transaction, steps| Transaction {
            origin: one.origin,
            steps,
        };
        (with(self, a), with(other, b))
    }

    /// Turns this transaction, which was not applied, into the one that does
    /// the same after `next`. Gives `false` if something `next` did would be
    /// lost with it.
    pub(crate) fn carry(&mut self, next: &Transaction) -> bool {
        let priority = Priority {
            left: Side::A,
            wins: Side::B,
        };
        match meet(&self.steps, &next.steps, priority) {
            Ok(met) => {
                self.steps = met.a;
                !met.lost.1
            }
            Err(_) => false,
        }
    }
}

fn loser(clash: Clash, priority: Priority) -> Side {
    match clash {
        Clash::Loses(side) => side,
        Clash::Loser => other(priority.wins),
    }
}

/// Takes the steps of two edits past each other.
pub(crate) fn meet(a: &[Step], b: &[Step], priority: Priority) -> Result {
    let mut met = Met {
        a: Vec::new(),
        b: b.to_vec(),
        lost: (false, false),
    };
    for step in a {
        let mut one = vec![step.clone()];
        let mut rest = Vec::new();
        for next in std::mem::take(&mut met.b) {
            let past = match one.as_slice() {
                [step] => meet_steps(step, &next, priority)?,
                steps => meet(steps, &[next], priority)?,
            };
            one = past.a;
            past.b.into_iter().for_each(|s| push_joined(&mut rest, s));
            met.lost.0 |= past.lost.0;
            met.lost.1 |= past.lost.1;
        }
        one.into_iter().for_each(|s| push_joined(&mut met.a, s));
        met.b = rest;
    }
    Ok(met)
}

/// The order in which [`meet_steps`] takes the kinds of steps.
fn rank(step: &Step) -> u8 {
    match step {
        Step::Cells(_) => 0,
        Step::Set { .. } => 1,
        Step::SetName { .. } => 2,
        Step::SetActive { .. } => 3,
        Step::SetMeta { .. } => 4,
        Step::SetTheme { .. } => 5,
        Step::AddStyle { .. } => 6,
        Step::RemoveStyle { .. } => 7,
        Step::Rename { .. } => 8,
        Step::Sheets(_) => 9,
        Step::Rearrange(_) => 10,
    }
}

fn meet_steps(a: &Step, b: &Step, priority: Priority) -> Result {
    if rank(a) > rank(b) {
        let met = meet_steps(b, a, swapped(priority));
        return met.map(Met::swapped).map_err(Clash::swapped);
    }
    let both = || Ok(Met::both(a.clone(), b.clone()));
    let wins = |a: Step, b: Step, equal: bool| {
        // Of two that set the same thing, one goes.
        let (a, b) = match (equal, priority.wins) {
            (true, _) => (Vec::new(), Vec::new()),
            (_, Side::A) => (vec![a], Vec::new()),
            (_, Side::B) => (Vec::new(), vec![b]),
        };
        let lost = (!equal && a.is_empty(), !equal && b.is_empty());
        Ok(Met { a, b, lost })
    };
    match (a, b) {
        (Step::Cells(a), Step::Cells(b)) => Ok(cells_meet_cells(a, b, priority)),
        (Step::Cells(cells), Step::AddStyle { id, .. }) => {
            let cells = restyled(cells, |style| style + u32::from(style >= id.0));
            Ok(Met::both(Step::Cells(cells), b.clone()))
        }
        (Step::Cells(cells), Step::RemoveStyle { id, .. }) => {
            if compact(cells)
                .iter()
                .any(|c| c.style.is_some_and(|(_, new)| new == *id))
            {
                return Ok(stays_for(a, b));
            }
            let cells = restyled(cells, |style| style - u32::from(style > id.0));
            Ok(Met::both(Step::Cells(cells), b.clone()))
        }
        (Step::Cells(cells), Step::Rename { old, new, .. }) => {
            let follow = Follow::Name { old, new };
            Ok(cells_follow(cells, b, |change| {
                Some((change.sheet, change.at, &follow))
            }))
        }
        (Step::Cells(cells), Step::Sheets(list)) => Ok(cells_meet_sheets(cells, list)),
        (Step::Cells(cells), Step::Rearrange(step)) => match step.change {
            Change::Sort { .. } => Ok(cells_meet_sort(cells, step)),
            _ => {
                let follow = Follow::of(step);
                Ok(cells_follow(cells, b, |change| {
                    let (sheet, at) = step.change.cell(change.sheet, change.at)?;
                    Some((sheet, at, &follow))
                }))
            }
        },
        (
            Step::Set { sheet, old, new },
            Step::Set {
                sheet: other_sheet,
                old: other_old,
                new: other_new,
            },
        ) if sheet == other_sheet => {
            if new.is_same_setting(other_new) {
                let set = |old: &SheetSetting, new: &SheetSetting| Step::Set {
                    sheet: *sheet,
                    old: old.clone(),
                    new: new.clone(),
                };
                return wins(set(other_new, new), set(new, other_new), new == other_new);
            }
            if let (SheetSetting::Merged(one, true), SheetSetting::Merged(two, true)) =
                (new, other_new)
                && one.intersects(two)
            {
                let undo = |old: &SheetSetting, new: &SheetSetting| Step::Set {
                    sheet: *sheet,
                    old: new.clone(),
                    new: old.clone(),
                };
                return Ok(match priority.wins {
                    Side::A => Met {
                        a: vec![undo(other_old, other_new), a.clone()],
                        b: Vec::new(),
                        lost: (false, true),
                    },
                    Side::B => Met {
                        a: Vec::new(),
                        b: vec![undo(old, new), b.clone()],
                        lost: (true, false),
                    },
                });
            }
            both()
        }
        (Step::Set { sheet, new, .. }, Step::Sheets(list)) => {
            let Some(index) = list.removed.iter().position(|s| s.id == *sheet) else {
                return both();
            };
            let mut list = list.clone();
            new.put(&mut list.removed[index].props);
            Ok(gone_with(Step::Sheets(list)))
        }
        (Step::Set { sheet, old, new }, Step::Rearrange(step)) => {
            Ok(setting_follows(*sheet, old, new, step))
        }
        (
            Step::SetName { key, new, .. },
            Step::SetName {
                key: other_key,
                new: other_new,
                ..
            },
        ) if key == other_key => {
            let set = |old: &Option<DefinedName>, new: &Option<DefinedName>| Step::SetName {
                key: key.clone(),
                old: old.clone(),
                new: new.clone(),
            };
            wins(set(other_new, new), set(new, other_new), new == other_new)
        }
        (
            Step::SetName { key, old, new },
            Step::Rename {
                old: was,
                new: name,
                ..
            },
        ) => Ok(name_follows(
            key,
            old,
            new,
            b,
            &[Follow::Name {
                old: was,
                new: name,
            }],
        )),
        (Step::SetName { key, old, new }, Step::Sheets(list)) => {
            let gone: Vec<Follow> = list.removed.iter().map(gone).collect();
            Ok(name_follows(key, old, new, b, &gone))
        }
        (Step::SetName { key, old, new }, Step::Rearrange(step)) => {
            Ok(name_follows(key, old, new, b, &[Follow::of(step)]))
        }
        (Step::SetActive { new, .. }, Step::SetActive { new: other_new, .. }) => {
            let set = |old: SheetId, new: SheetId| Step::SetActive { old, new };
            wins(
                set(*other_new, *new),
                set(*new, *other_new),
                new == other_new,
            )
        }
        (Step::SetMeta { new, .. }, Step::SetMeta { new: other_new, .. }) => {
            let set = |old: &Metadata, new: &Metadata| Step::SetMeta {
                old: Box::new(old.clone()),
                new: Box::new(new.clone()),
            };
            wins(set(other_new, new), set(new, other_new), new == other_new)
        }
        (Step::SetTheme { new, .. }, Step::SetTheme { new: other_new, .. }) => {
            let set = |old: &Theme, new: &Theme| Step::SetTheme {
                old: Box::new(old.clone()),
                new: Box::new(new.clone()),
            };
            wins(set(other_new, new), set(new, other_new), new == other_new)
        }
        (
            Step::AddStyle { id, style },
            Step::AddStyle {
                id: other_id,
                style: other_style,
            },
        ) => {
            if id == other_id && style == other_style {
                return Ok(Met::default());
            }
            let first = id < other_id || (id == other_id && priority.left == Side::A);
            let add = |id: &StyleId, up: bool, style: &CellStyle| Step::AddStyle {
                id: StyleId(id.0 + u32::from(up)),
                style: Box::new(style.clone()),
            };
            Ok(Met::both(
                add(id, !first, style),
                add(other_id, first, other_style),
            ))
        }
        (
            Step::AddStyle { id, style },
            Step::RemoveStyle {
                id: gone,
                style: gone_style,
            },
        ) => Ok(Met::both(
            Step::AddStyle {
                id: StyleId(id.0 - u32::from(id > gone)),
                style: style.clone(),
            },
            Step::RemoveStyle {
                id: StyleId(gone.0 + u32::from(id <= gone)),
                style: gone_style.clone(),
            },
        )),
        (
            Step::RemoveStyle { id, style },
            Step::RemoveStyle {
                id: other_id,
                style: other_style,
            },
        ) => {
            if id == other_id {
                return Ok(Met::default());
            }
            let remove = |id: &StyleId, down: bool, style: &CellStyle| Step::RemoveStyle {
                id: StyleId(id.0 - u32::from(down)),
                style: Box::new(style.clone()),
            };
            Ok(Met::both(
                remove(id, id > other_id, style),
                remove(other_id, other_id > id, other_style),
            ))
        }
        (Step::AddStyle { id, .. }, Step::Sheets(list)) => {
            let mut list = list.clone();
            for sheet in list.removed.iter_mut().chain(&mut list.added) {
                let up = |style| style + u32::from(style >= id.0);
                sheet.cells.restyle(up);
            }
            Ok(Met::both(a.clone(), Step::Sheets(list)))
        }
        (Step::RemoveStyle { id, .. }, Step::Sheets(list)) => {
            let sheets = || list.removed.iter().chain(&list.added);
            let mut cells = sheets().flat_map(|sheet| sheet.cells.values());
            if cells.any(|cell| cell.style == *id) {
                return Ok(stays_for(b, a).swapped());
            }
            let mut list = list.clone();
            for sheet in list.removed.iter_mut().chain(&mut list.added) {
                let down = |style| style - u32::from(style > id.0);
                sheet.cells.restyle(down);
            }
            Ok(Met::both(a.clone(), Step::Sheets(list)))
        }
        (
            Step::Rename { sheet, old, new },
            Step::Rename {
                sheet: other_sheet,
                new: other_new,
                ..
            },
        ) => {
            if sheet != other_sheet {
                return if same_sheet_name(new, other_new) {
                    Err(Clash::Loser)
                } else {
                    both()
                };
            }
            let _ = old;
            let name = |old: &String, new: &String| Step::Rename {
                sheet: *sheet,
                old: old.clone(),
                new: new.clone(),
            };
            wins(name(other_new, new), name(new, other_new), new == other_new)
        }
        (Step::Rename { sheet, old, new }, Step::Sheets(list)) => {
            let taken = |sheet: &Sheet| same_sheet_name(sheet.name(), new);
            if list.added.iter().any(taken) {
                return Err(Clash::Loser);
            }
            let follow = Follow::Name { old, new };
            let mut met = sheets_follow(list, a, &follow);
            for removed in list.removed.iter().filter(|removed| removed.id == *sheet) {
                let Some(Step::Sheets(list)) = met.a.last_mut() else {
                    unreachable!("the sheets come last");
                };
                let mut there = list.removed.iter_mut();
                if let Some(sheet) = there.find(|other| other.id == removed.id) {
                    sheet.props.name.clone_from(new);
                }
                met.b = Vec::new();
                met.lost.1 = true;
            }
            Ok(met.swapped())
        }
        (Step::Rename { sheet, old, new }, Step::Rearrange(step)) => {
            let mut step = step.clone();
            let (from, to) = step.change.sheets();
            if from == *sheet {
                step.from.clone_from(new);
            }
            if to == *sheet {
                step.to.clone_from(new);
            }
            let fixes = reworded_follow(&mut step, &Follow::Name { old, new });
            let mut met = Met::both(a.clone(), Step::Rearrange(step));
            if !fixes.is_empty() {
                met.a.insert(0, Step::Cells(fixes));
            }
            Ok(met)
        }
        (Step::Sheets(one), Step::Sheets(two)) => sheets_meet(one, two, priority),
        (Step::Sheets(list), Step::Rearrange(step)) => sheets_meet_rearrange(list, step),
        (Step::Rearrange(one), Step::Rearrange(two)) => rearranges_meet(one, two, priority),
        _ => both(),
    }
}

/// `b` as it is after a step that it takes along when it goes.
fn gone_with(b: Step) -> Met {
    Met {
        a: Vec::new(),
        b: vec![b],
        lost: (true, false),
    }
}

/// Something is taken out that the other step starts to use: it stays.
fn stays_for(user: &Step, removal: &Step) -> Met {
    Met {
        a: vec![removal.inverted(), user.clone()],
        b: Vec::new(),
        lost: (false, false),
    }
}

fn gone(sheet: &Sheet) -> Follow<'_> {
    Follow::Gone { name: sheet.name() }
}

// ----- cells -----------------------------------------------------------------

/// The changes with one for each cell, and none that changes nothing.
fn compact(cells: &[CellChange]) -> Vec<CellChange> {
    let mut places: HashMap<(SheetId, CellRef), usize> = HashMap::with_capacity(cells.len());
    let mut all: Vec<CellChange> = Vec::with_capacity(cells.len());
    for change in cells {
        let place = *places.entry((change.sheet, change.at)).or_insert(all.len());
        match all.get_mut(place) {
            None => all.push(change.clone()),
            Some(known) => {
                if let Some((_, new)) = change.style {
                    known.style = Some((
                        known
                            .style
                            .map_or(change.style, Some)
                            .map_or(new, |(old, _)| old),
                        new,
                    ));
                }
                known.content = match (known.content.take(), &change.content) {
                    (Some(first), Some(next)) => Some(first.then(next)),
                    (first, next) => first.or_else(|| next.clone()),
                };
            }
        }
    }
    for change in &mut all {
        change.style = change.style.filter(|(old, new)| old != new);
        let content = change.content.take();
        change.content = content.filter(|content| !content.changes_nothing());
    }
    all.retain(|change| change.content.is_some() || change.style.is_some());
    all
}

/// The same formula with another text.
fn reworded(content: &CellContent, text: &str) -> CellContent {
    match content {
        CellContent::Formula { cached, fills, .. } => CellContent::Formula {
            text: text.to_owned(),
            cached: cached.clone(),
            fills: *fills,
        },
        other => other.clone(),
    }
}

impl ContentChange {
    fn then(self, next: &ContentChange) -> ContentChange {
        match (self, next) {
            (ContentChange::Set { old, .. }, ContentChange::Set { new, .. }) => {
                ContentChange::Set {
                    old,
                    new: new.clone(),
                }
            }
            (ContentChange::Set { old, new }, ContentChange::Text { new: text, .. }) => {
                ContentChange::Set {
                    old,
                    new: reworded(&new, text),
                }
            }
            (ContentChange::Text { old: text, .. }, ContentChange::Set { old, new }) => {
                ContentChange::Set {
                    old: reworded(old, &text),
                    new: new.clone(),
                }
            }
            (ContentChange::Text { old, .. }, ContentChange::Text { new, .. }) => {
                ContentChange::Text {
                    old,
                    new: new.clone(),
                }
            }
        }
    }

    /// The formula there is after the change.
    fn new_text(&self) -> Option<&str> {
        match self {
            ContentChange::Set { new, .. } => formula_of(new),
            ContentChange::Text { new, .. } => Some(new),
        }
    }

    /// The change with other texts for the formulas before and after it.
    fn map(
        &self,
        old: impl Fn(&str) -> Option<String>,
        new: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let change = |content: &CellContent, f: &dyn Fn(&str) -> Option<String>| {
            let mut content = content.clone();
            if let CellContent::Formula { text, .. } = &mut content
                && let Some(other) = f(text)
            {
                *text = other;
            }
            content
        };
        match self {
            ContentChange::Set { old: a, new: b } => ContentChange::Set {
                old: change(a, &old),
                new: change(b, &new),
            },
            ContentChange::Text { old: a, new: b } => ContentChange::Text {
                old: old(a).unwrap_or_else(|| a.clone()),
                new: new(b).unwrap_or_else(|| b.clone()),
            },
        }
    }

    /// The change that is made over another one of the same cell.
    fn over(&self, other: &ContentChange) -> ContentChange {
        match (self, other) {
            (ContentChange::Text { new, .. }, ContentChange::Text { new: old, .. }) => {
                ContentChange::Text {
                    old: old.clone(),
                    new: new.clone(),
                }
            }
            (ContentChange::Set { old: was, new }, ContentChange::Text { new: text, .. }) => {
                ContentChange::Set {
                    old: reworded(was, text),
                    new: new.clone(),
                }
            }
            (ContentChange::Text { new: text, .. }, ContentChange::Set { old: was, new: old }) => {
                ContentChange::Set {
                    old: old.clone(),
                    new: reworded(was, text),
                }
            }
            (ContentChange::Set { new, .. }, ContentChange::Set { new: old, .. }) => {
                ContentChange::Set {
                    old: old.clone(),
                    new: new.clone(),
                }
            }
        }
    }

    fn changes_nothing(&self) -> bool {
        match self {
            ContentChange::Set { old, new } => same_content(old, new),
            ContentChange::Text { old, new } => old == new,
        }
    }
}

fn formula_of(content: &CellContent) -> Option<&str> {
    match content {
        CellContent::Formula { text, .. } => Some(text),
        CellContent::Value(_) => None,
    }
}

fn restyled(cells: &[CellChange], f: impl Fn(u32) -> u32) -> Vec<CellChange> {
    let mut cells = compact(cells);
    for change in &mut cells {
        change.style = change
            .style
            .map(|(a, b)| (StyleId(f(a.0)), StyleId(f(b.0))));
    }
    cells
}

fn cells_step(cells: Vec<CellChange>) -> Vec<Step> {
    if cells.is_empty() {
        Vec::new()
    } else {
        vec![Step::Cells(cells)]
    }
}

fn cells_meet_cells(a: &[CellChange], b: &[CellChange], priority: Priority) -> Met {
    let mut a = compact(a);
    let mut b = compact(b);
    let places: HashMap<_, _> = b
        .iter()
        .enumerate()
        .map(|(i, c)| ((c.sheet, c.at), i))
        .collect();
    let mut lost = (false, false);
    for one in &mut a {
        let Some(two) = places.get(&(one.sheet, one.at)).map(|i| &mut b[*i]) else {
            continue;
        };
        if let (Some(x), Some(y)) = (one.style, two.style) {
            let equal = x.1 == y.1;
            let wins = !equal && priority.wins == Side::A;
            one.style = wins.then_some((y.1, x.1));
            two.style = (!equal && !wins).then_some((x.1, y.1));
            lost.0 |= !equal && !wins;
            lost.1 |= wins;
        }
        if let (Some(x), Some(y)) = (&one.content, &two.content) {
            let (x_over_y, y_over_x) = (x.over(y), y.over(x));
            let equal = x_over_y.changes_nothing();
            let wins = !equal && priority.wins == Side::A;
            one.content = wins.then_some(x_over_y);
            two.content = (!equal && !wins).then_some(y_over_x);
            lost.0 |= !equal && !wins;
            lost.1 |= wins;
        }
    }
    let kept = |cells: Vec<CellChange>| {
        let changes = |c: &CellChange| c.content.is_some() || c.style.is_some();
        cells_step(cells.into_iter().filter(changes).collect())
    };
    Met {
        a: kept(a),
        b: kept(b),
        lost,
    }
}

/// Cells and a step that moves them or changes what their formulas point
/// to: `at` says where each goes and what its formula follows.
fn cells_follow<'f>(
    cells: &[CellChange],
    step: &Step,
    at: impl Fn(&CellChange) -> Option<(SheetId, CellRef, &'f Follow<'f>)>,
) -> Met {
    let mut carried = Vec::new();
    // What the step needs done first, for nothing to be lost by it.
    let mut first = Vec::new();
    let mut lost = false;
    for change in compact(cells) {
        let Some((sheet, place, follow)) = at(&change) else {
            first.push(change.inverted());
            lost = true;
            continue;
        };
        let (was, now) = (Some(change.sheet), Some(sheet));
        let content = change.content.as_ref().map(|content| {
            let traced = content
                .new_text()
                .map_or(Traced::default(), |text| follow.trace(text, was, now));
            if let (Some(before), Some(text)) = (traced.before, content.new_text()) {
                first.push(CellChange::text(change.sheet, change.at, text, before));
            }
            lost |= traced.lossy;
            content.map(
                |text| follow.after(text, was, now),
                |_| traced.after.clone(),
            )
        });
        carried.push(CellChange {
            sheet,
            at: place,
            content,
            style: change.style,
        });
    }
    let mut b = cells_step(first);
    b.push(step.clone());
    Met {
        a: cells_step(carried),
        b,
        lost: (lost, false),
    }
}

fn cells_meet_sheets(cells: &[CellChange], list: &SheetList) -> Met {
    let mut list = list.clone();
    let mut stay = Vec::new();
    let mut lost = false;
    for change in compact(cells) {
        match list
            .removed
            .iter_mut()
            .find(|sheet| sheet.id == change.sheet)
        {
            Some(sheet) => {
                change.make(&mut sheet.cells);
                lost = true;
            }
            None => stay.push(change),
        }
    }
    let names: Vec<String> = list.removed.iter().map(|s| s.name().to_owned()).collect();
    let mut met = Met {
        a: cells_step(stay),
        b: vec![Step::Sheets(Box::new(list))],
        lost: (lost, false),
    };
    for name in &names {
        let follow = Follow::Gone { name };
        let sheets = met.b.pop().expect("the sheets come last");
        let [Step::Cells(cells)] = met.a.as_slice() else {
            met.b.push(sheets);
            break;
        };
        let next = cells_follow(cells, &sheets, |c| Some((c.sheet, c.at, &follow)));
        met.a = next.a;
        met.lost.0 |= next.lost.0;
        next.b
            .into_iter()
            .for_each(|step| push_joined(&mut met.b, step));
    }
    met
}

/// How far a sort takes a cell down and right.
fn sorted_by(change: &Change, sheet: SheetId, at: CellRef) -> Option<(CellRef, i64, i64)> {
    let (_, to) = change.cell(sheet, at)?;
    Some((
        to,
        i64::from(to.row) - i64::from(at.row),
        i64::from(to.col) - i64::from(at.col),
    ))
}

/// What is set in a line that is sorted goes with it: the value to its new
/// place, and a formula with its references as far from it as they were.
fn cells_meet_sort(cells: &[CellChange], sort: &Rearrange) -> Met {
    let Change::Sort { sheet, range, .. } = &sort.change else {
        unreachable!("a sort");
    };
    let mut sort = sort.clone();
    let mut known: HashMap<CellRef, Reworded> = sort
        .reworded
        .drain(..)
        .map(|formula| (formula.at, formula))
        .collect();
    let mut carried = Vec::new();
    for mut change in compact(cells) {
        if change.sheet == *sheet
            && range.contains(change.at)
            && let Some((to, rows, cols)) = sorted_by(&sort.change, *sheet, change.at)
        {
            if let Some(content) = &change.content {
                let entry = known.remove(&change.at);
                let moved = |text: &str| {
                    let new = offset_text(text, rows, cols);
                    (new != text && (rows, cols) != (0, 0)).then_some(new)
                };
                let new = content.new_text().and_then(moved);
                if let (Some(old), Some(new)) = (content.new_text(), &new) {
                    let formula = Reworded {
                        at: change.at,
                        old: old.to_owned(),
                        new: new.clone(),
                    };
                    known.insert(change.at, formula);
                }
                let was = entry.map(|formula| formula.new);
                change.content = Some(content.map(|_| was.clone(), |_| new.clone()));
            }
            change.at = to;
        }
        carried.push(change);
    }
    sort.reworded = known.into_values().collect();
    sort.reworded.sort_by_key(|formula| formula.at);
    Met {
        a: cells_step(carried),
        b: vec![Step::Rearrange(Box::new(sort))],
        lost: (false, false),
    }
}

// ----- settings and names ----------------------------------------------------

fn setting_follows(
    sheet: SheetId,
    old: &SheetSetting,
    new: &SheetSetting,
    step: &Rearrange,
) -> Met {
    let set = |sheet, old: SheetSetting, new: SheetSetting| Step::Set { sheet, old, new };
    let moved = Step::Rearrange(Box::new(step.clone()));
    let Some((after_sheet, after)) = new.follow(sheet, &step.change) else {
        return Met {
            a: Vec::new(),
            b: vec![set(sheet, new.clone(), old.clone()), moved],
            lost: (true, false),
        };
    };
    let mut b = Vec::new();
    let back = after.follow(after_sheet, &step.change.inverted());
    let lossy = back.as_ref().is_none_or(|(_, back)| back != new);
    if let Some((_, before)) = back.filter(|_| lossy) {
        b.extend(replace(sheet, new, &before));
    }
    b.push(moved);
    let was = old.follow(sheet, &step.change).map(|(_, old)| old);
    let a = match was {
        Some(was) if was != after => vec![set(after_sheet, was, after)],
        _ => Vec::new(),
    };
    Met {
        a,
        b,
        lost: (lossy, false),
    }
}

/// The steps that put one setting in the place of another.
pub(crate) fn replace(sheet: SheetId, old: &SheetSetting, new: &SheetSetting) -> Vec<Step> {
    let set = |old: SheetSetting, new: SheetSetting| Step::Set { sheet, old, new };
    if old.is_same_setting(new) {
        return vec![set(old.clone(), new.clone())];
    }
    let off = |setting: &SheetSetting| match setting {
        SheetSetting::ColumnWidth(col, _) => SheetSetting::ColumnWidth(*col, None),
        SheetSetting::RowHeight(row, _) => SheetSetting::RowHeight(*row, None),
        SheetSetting::Merged(range, _) => SheetSetting::Merged(*range, false),
        other => other.clone(),
    };
    vec![set(old.clone(), off(old)), set(off(new), new.clone())]
}

fn name_follows(
    key: &str,
    old: &Option<DefinedName>,
    new: &Option<DefinedName>,
    step: &Step,
    follows: &[Follow],
) -> Met {
    let set = |old: &Option<DefinedName>, new: &Option<DefinedName>| Step::SetName {
        key: key.to_owned(),
        old: old.clone(),
        new: new.clone(),
    };
    let (mut was, mut now) = (old.clone(), new.clone());
    let mut first = new.clone();
    let mut lost = false;
    for follow in follows {
        if let Some(defined) = &mut was
            && let Some(text) = follow.after(&defined.refers_to, None, None)
        {
            defined.refers_to = text;
        }
        if let (Some(defined), Some(first)) = (&mut now, &mut first) {
            let traced = follow.trace(&defined.refers_to, None, None);
            lost |= traced.lossy;
            // Of several sheets that go, each takes what points to it.
            if let Some(before) = traced.before {
                first.refers_to = before;
            }
            if let Some(after) = traced.after {
                defined.refers_to = after;
            }
        }
    }
    let mut b = Vec::new();
    if first != *new {
        b.push(set(new, &first));
    }
    b.push(step.clone());
    Met {
        a: if was == now {
            Vec::new()
        } else {
            vec![set(&was, &now)]
        },
        b,
        lost: (lost, false),
    }
}

// ----- sheets ----------------------------------------------------------------

/// Sheets put in or taken out, and a change that their own formulas follow
/// too: `a` are the sheets, `b` the change.
fn sheets_follow(list: &SheetList, step: &Step, follow: &Follow) -> Met {
    let mut list = list.clone();
    let mut first = Vec::new();
    let mut lost = false;
    for sheet in &mut list.added {
        let own = Some(sheet.id);
        let id = sheet.id;
        for (at, text) in sheet.cells.formulas() {
            let traced = follow.trace(text, own, own);
            lost |= traced.lossy;
            if let Some(before) = traced.before {
                first.push(CellChange::text(id, at, text, before));
            }
        }
    }
    for sheet in list.added.iter_mut().chain(&mut list.removed) {
        let own = Some(sheet.id);
        sheet.reword(follow, own, |_| {});
    }
    let mut b = cells_step(first);
    b.push(step.clone());
    Met {
        a: vec![Step::Sheets(Box::new(list))],
        b,
        lost: (lost, false),
    }
}

fn sheets_meet(a: &SheetList, b: &SheetList, priority: Priority) -> Result {
    let ids = |sheets: &[Sheet]| sheets.iter().map(Sheet::id).collect::<Vec<_>>();
    let same_name = a.added.iter().any(|one| {
        let mut others = b.added.iter();
        others.any(|two| one.id == two.id || same_sheet_name(one.name(), two.name()))
    });
    let merged = merged_order(a, b, priority);
    if same_name || merged.is_empty() {
        return Err(Clash::Loser);
    }
    let both = |one: &SheetList, two: &SheetList| {
        let gone = ids(&two.removed);
        let mut added = one.added.clone();
        let mut first = Vec::new();
        let mut lost = false;
        for name in two.removed.iter().map(Sheet::name) {
            let follow = Follow::Gone { name };
            for sheet in &mut added {
                let (id, own) = (sheet.id, Some(sheet.id));
                for (at, text) in sheet.cells.formulas() {
                    let traced = follow.trace(text, own, own);
                    lost |= traced.lossy;
                    if let Some(before) = traced.before {
                        first.push(CellChange::text(id, at, text, before));
                    }
                }
                sheet.reword(&follow, own, |_| {});
            }
        }
        let list = SheetList {
            old: two.new.clone(),
            new: merged.clone(),
            removed: one
                .removed
                .iter()
                .filter(|sheet| !gone.contains(&sheet.id))
                .cloned()
                .collect(),
            added,
        };
        (list, first, lost)
    };
    let (one, before_b, lost_a) = both(a, b);
    let (two, before_a, lost_b) = both(b, a);
    let steps = |first: Vec<CellChange>, list: SheetList| {
        let mut steps = cells_step(first);
        if list.old != list.new {
            steps.push(Step::Sheets(Box::new(list)));
        }
        steps
    };
    Ok(Met {
        a: steps(before_a, one),
        b: steps(before_b, two),
        lost: (lost_a, lost_b),
    })
}

/// The order of the sheets once both have changed it: that of the one who
/// wins, or of the only one who moved a sheet, with the sheets the other put
/// in after the ones they were put after.
fn merged_order(a: &SheetList, b: &SheetList, priority: Priority) -> Vec<SheetId> {
    let moved = |list: &SheetList| {
        let stay = |ids: &[SheetId], other: &[SheetId]| -> Vec<SheetId> {
            ids.iter()
                .filter(|id| other.contains(id))
                .copied()
                .collect()
        };
        stay(&list.old, &list.new) != stay(&list.new, &list.old)
    };
    let (base, other) = match (moved(a), moved(b), priority.wins) {
        (true, false, _) => (a, b),
        (false, true, _) => (b, a),
        (_, _, Side::A) => (a, b),
        (_, _, Side::B) => (b, a),
    };
    let mut order = base.new.clone();
    order.retain(|id| other.new.contains(id) || !other.old.contains(id));
    for (index, id) in other.new.iter().enumerate() {
        if other.old.contains(id) {
            continue;
        }
        let mut before = other.new[..index].iter().rev();
        let after = before.find_map(|id| order.iter().position(|there| there == id));
        order.insert(after.map_or(0, |at| at + 1), *id);
    }
    order
}

fn sheets_meet_rearrange(list: &SheetList, step: &Rearrange) -> Result {
    let (from, to) = step.change.sheets();
    let gone = |id: SheetId| list.removed.iter().position(|sheet| sheet.id == id);
    if gone(from).is_none() && gone(to).is_none() {
        let moved = Step::Rearrange(Box::new(step.clone()));
        return Ok(sheets_follow(list, &moved, &Follow::of(step)));
    }
    let mut list = list.clone();
    let index = gone(from).ok_or(Clash::Loses(Side::B))?;
    if !list.removed[index].rearrange(step) {
        // A cut from or to a sheet that goes.
        return Err(Clash::Loses(Side::B));
    }
    // The other sheets in the list may point to the one that goes.
    let own = list.removed[index].id;
    let follow = Follow::of(step);
    for sheet in list.removed.iter_mut().filter(|sheet| sheet.id != own) {
        let id = Some(sheet.id);
        sheet.reword(&follow, id, |_| {});
    }
    Ok(Met {
        a: vec![Step::Sheets(Box::new(list))],
        b: Vec::new(),
        lost: (false, true),
    })
}

// ----- cells that move -------------------------------------------------------

/// Lets the formulas a sort changes follow something else, and gives what
/// that must do first: `sort` is then as it is after it.
fn reworded_follow(sort: &mut Rearrange, follow: &Follow) -> Vec<CellChange> {
    let sheet = sort.change.sheets().0;
    let own = Some(sheet);
    let mut first = Vec::new();
    for formula in &mut sort.reworded {
        let traced = follow.trace(&formula.new, own, own);
        if let Some(before) = traced.before
            && let Some((sheet, at)) = sort.change.cell(sheet, formula.at)
        {
            first.push(CellChange::text(sheet, at, &formula.new, before));
        }
        if let Some(old) = follow.after(&formula.old, own, own) {
            formula.old = old;
        }
        if let Some(new) = traced.after {
            formula.new = new;
        }
    }
    sort.reworded.retain(|formula| formula.old != formula.new);
    first
}

fn rearranges_meet(a: &Rearrange, b: &Rearrange, priority: Priority) -> Result {
    let (after_b, after_a) = meet_changes(&a.change, &b.change, priority.left)?;
    // The one that is changed by the other, and what the other must do
    // before it for that.
    let carried = |one: &Rearrange, two: &Rearrange, changes: Vec<Change>| {
        let mut first = Vec::new();
        let mut one = one.clone();
        if !one.reworded.is_empty() {
            first = reworded_follow(&mut one, &Follow::of(two));
            for formula in &mut one.reworded {
                let sheet = one.change.sheets().0;
                if let Some((_, at)) = two.change.cell(sheet, formula.at) {
                    formula.at = at;
                }
            }
            one.reworded.sort_by_key(|formula| formula.at);
        }
        let steps = changes.into_iter().map(|change| {
            Step::Rearrange(Box::new(Rearrange {
                change,
                from: one.from.clone(),
                to: one.to.clone(),
                reworded: one.reworded.clone(),
            }))
        });
        (steps.collect::<Vec<_>>(), first)
    };
    let (one, before_b) = carried(a, b, after_b);
    let (two, before_a) = carried(b, a, after_a);
    let with = |first: Vec<CellChange>, rest: Vec<Step>| {
        let mut steps = cells_step(first);
        steps.extend(rest);
        steps
    };
    Ok(Met {
        a: with(before_a, one),
        b: with(before_b, two),
        lost: (false, false),
    })
}

/// Two moves of cells, each after the other. `left` puts its lines first
/// where both put some in at one place.
pub(crate) fn meet_changes(
    a: &Change,
    b: &Change,
    left: Side,
) -> Result<(Vec<Change>, Vec<Change>)> {
    let both = |a: Change, b: Change| Ok((vec![a], vec![b]));
    match (a, b) {
        (
            &Change::Shift {
                sheet,
                rows,
                at: p,
                count: n,
            },
            &Change::Shift {
                sheet: other_sheet,
                rows: other_rows,
                at: q,
                count: m,
            },
        ) => {
            if sheet != other_sheet || rows != other_rows {
                return both(a.clone(), b.clone());
            }
            let shift = |at: u32, count: i64| Change::Shift {
                sheet,
                rows,
                at,
                count,
            };
            let lines = |count: i64| count.unsigned_abs() as u32;
            match (n > 0, m > 0) {
                (true, true) => {
                    let first = p < q || (p == q && left == Side::A);
                    let (p, q) = if first {
                        (p, q + lines(n))
                    } else {
                        (p + lines(m), q)
                    };
                    both(shift(p, n), shift(q, m))
                }
                (true, false) => Ok(put_in_among(p, n, q, lines(m), shift)),
                (false, true) => {
                    let (b, a) = put_in_among(q, m, p, lines(n), shift);
                    Ok((a, b))
                }
                (false, false) => {
                    let less = |at: u32, count: u32, other: u32, others: u32| {
                        let end = at + count;
                        let shared = end.min(other + others).saturating_sub(at.max(other));
                        let up = at.saturating_sub(other).min(others);
                        let left = count - shared;
                        (left > 0).then(|| shift(at - up, -i64::from(left)))
                    };
                    let one = less(p, lines(n), q, lines(m));
                    let two = less(q, lines(m), p, lines(n));
                    Ok((one.into_iter().collect(), two.into_iter().collect()))
                }
            }
        }
        (Change::Shift { .. }, Change::Sort { .. }) => {
            let sorted = sort_past_shift(b, a).ok_or(Clash::Loses(Side::B))?;
            Ok((vec![a.clone()], sorted.into_iter().collect()))
        }
        (Change::Shift { .. }, Change::Move { .. }) => {
            let cut = cut_past_shift(b, a).ok_or(Clash::Loses(Side::B))?;
            both(a.clone(), cut)
        }
        (Change::Sort { .. } | Change::Move { .. }, Change::Shift { .. }) => {
            let met = meet_changes(b, a, other(left)).map_err(Clash::swapped)?;
            Ok((met.1, met.0))
        }
        _ if a == b => Ok((Vec::new(), Vec::new())),
        _ => {
            let apart = blocks(a).iter().all(|(sheet, range)| {
                let mut others = blocks(b).into_iter();
                others.all(|(other, two)| other != *sheet || !two.intersects(range))
            });
            if apart {
                both(a.clone(), b.clone())
            } else {
                Err(Clash::Loser)
            }
        }
    }
}

/// Lines put in at `p` and `lines` lines taken out from `q`.
fn put_in_among(
    p: u32,
    count: i64,
    q: u32,
    lines: u32,
    shift: impl Fn(u32, i64) -> Change,
) -> (Vec<Change>, Vec<Change>) {
    let put = count as u32;
    let out = |at: u32, lines: u32| shift(at, -i64::from(lines));
    if p <= q {
        (vec![shift(p, count)], vec![out(q + put, lines)])
    } else if p >= q + lines {
        (vec![shift(p - lines, count)], vec![out(q, lines)])
    } else {
        // They stay, and those around them go.
        let above = p - q;
        let below = out(q + put, lines - above);
        (vec![shift(q, count)], vec![out(q, above), below])
    }
}

/// A sort after lines were put in or taken out; `Some(None)` once all it
/// sorts has gone, `None` if it cannot be made any more.
fn sort_past_shift(sort: &Change, shift: &Change) -> Option<Option<Change>> {
    let (
        Change::Sort {
            sheet,
            range,
            rows,
            places,
        },
        &Change::Shift {
            sheet: other,
            rows: across,
            at,
            count,
        },
    ) = (sort, shift)
    else {
        return None;
    };
    if *sheet != other {
        return Some(Some(sort.clone()));
    }
    let moved = shift.range(*sheet, *range).map(|(_, range)| range);
    let Some(moved) = moved else {
        return Some(None);
    };
    let sorted = |range: CellRange, places: Vec<u32>| Change::Sort {
        sheet: *sheet,
        range,
        rows: *rows,
        places,
    };
    let (first, last) = if *rows {
        (range.start.row, range.end.row)
    } else {
        (range.start.col, range.end.col)
    };
    if *rows != across || at <= first && count > 0 || at > last {
        return Some(Some(sorted(moved, places.clone())));
    }
    if count < 0 {
        // Lines above it are fine; some of its own are not.
        let end = at + count.unsigned_abs() as u32;
        return (end <= first).then(|| Some(sorted(moved, places.clone())));
    }
    // New lines among those that are sorted stay where they were put.
    let put = count as u32;
    let split = at - first;
    let past = |line: u32| if line >= split { line + put } else { line };
    let mut new: Vec<u32> = (0..places.len() as u32 + put).collect();
    for (old, place) in places.iter().enumerate() {
        new[past(old as u32) as usize] = past(*place);
    }
    Some(Some(sorted(moved, new)))
}

/// A cut and paste after lines were put in or taken out elsewhere.
fn cut_past_shift(cut: &Change, shift: &Change) -> Option<Change> {
    let Change::Move {
        from,
        range,
        to,
        at,
    } = cut
    else {
        return None;
    };
    let landed = CellRange::new(
        *at,
        CellRef::new(at.row + range.rows() - 1, at.col + range.cols() - 1),
    );
    let whole = |sheet: SheetId, range: CellRange| {
        let (_, moved) = shift.range(sheet, range)?;
        // As big as before, and none of its lines were among those that went.
        let kept = moved.rows() == range.rows() && moved.cols() == range.cols();
        let taken = match shift {
            Change::Shift {
                sheet: own,
                rows,
                at,
                count,
            } if *own == sheet && *count < 0 => {
                let gone = crate::step::lines(*rows, *at, count.unsigned_abs() as u32);
                intersection(&gone, &range).is_some()
            }
            _ => false,
        };
        (kept && !taken).then_some(moved)
    };
    Some(Change::Move {
        from: *from,
        range: whole(*from, *range)?,
        to: *to,
        at: whole(*to, landed)?.start,
    })
}

/// The ranges a sort or a cut and paste is about.
fn blocks(change: &Change) -> Vec<(SheetId, CellRange)> {
    match change {
        Change::Shift { .. } => Vec::new(),
        Change::Sort { sheet, range, .. } => vec![(*sheet, *range)],
        Change::Move { from, range, .. } => {
            let mut all = vec![(*from, *range)];
            all.extend(change.landed());
            all
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workbook;
    use crate::testing::{Rng, is_sound, random_edit, random_workbook, seeds};

    /// Two edits made to the same workbook lead to the same one whichever is
    /// made first.
    #[test]
    fn two_edits_meet_in_either_order() {
        let mut met = [0u32; 2];
        for seed in seeds(1_000) {
            let mut rng = Rng::new(seed);
            let mut start = random_workbook(&mut rng);
            // Now and then one of them takes back what was done before.
            let earlier = random_edit(&mut start, &mut rng, "");
            let (mut one, mut two) = (start.clone(), start.clone());
            two.next_sheet_id += 1_000;
            let same_names = rng.below(4) == 0;
            let a = if rng.below(3) == 0 {
                one.apply(&earlier.inverted()).unwrap();
                earlier.inverted()
            } else {
                random_edit(&mut one, &mut rng, if same_names { "" } else { "甲" })
            };
            let b = random_edit(&mut two, &mut rng, if same_names { "" } else { "乙" });
            let side = |first| if first { Side::A } else { Side::B };
            let priority = Priority {
                left: side(rng.below(2) == 0),
                wins: side(rng.below(2) == 0),
            };
            let clash = meet(&a.steps, &b.steps, priority).is_err();
            met[usize::from(clash)] += 1;
            let (a_after, b_after) = a.meet(&b, priority);
            let made = |book: &mut Workbook, steps: &Transaction, what: &str| {
                let steps = steps.steps.clone();
                if let Err(error) = book.apply_carried(steps.clone()) {
                    panic!(
                        "seed {seed}: {what}: {error:?}\n{:#?}\n{:#?}\n{steps:#?}",
                        a.steps, b.steps
                    );
                }
            };
            made(&mut one, &b_after, "b after a");
            made(&mut two, &a_after, "a after b");
            if one != two {
                let json = |book: &Workbook| serde_json::to_string_pretty(book).unwrap();
                let (x, y) = (json(&one), json(&two));
                let differs: Vec<_> = x
                    .lines()
                    .zip(y.lines())
                    .filter(|(x, y)| x != y)
                    .take(8)
                    .collect();
                panic!(
                    "seed {seed}: {priority:?} {differs:#?}\na: {:#?}\nb: {:#?}\nb after a: {:#?}\na after b: {:#?}",
                    a.steps, b.steps, b_after.steps, a_after.steps
                );
            }
            assert!(is_sound(&one), "seed {seed}");
        }
        assert!(met[0] > met[1] * 5, "{met:?}");
    }

    /// Undo and redo lead through the same states, to the letter.
    #[test]
    fn every_edit_is_taken_back_exactly() {
        for seed in seeds(1_000) {
            let mut rng = Rng::new(seed);
            let mut book = random_workbook(&mut rng);
            let mut states = vec![book.clone()];
            let mut edits = Vec::new();
            for _ in 0..4 {
                edits.push(random_edit(&mut book, &mut rng, ""));
                states.push(book.clone());
                assert!(is_sound(&book), "seed {seed}");
            }
            for (edit, state) in edits.iter().zip(&states).rev() {
                book.apply(&edit.inverted())
                    .unwrap_or_else(|error| panic!("seed {seed}: {error:?} {:#?}", edit.steps));
                assert!(book == *state, "seed {seed}: {:#?}", edit.steps);
            }
            for (edit, state) in edits.iter().zip(&states[1..]) {
                book.apply(edit).unwrap();
                assert!(book == *state, "seed {seed}");
            }
        }
    }
}
