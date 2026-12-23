//! The smallest changes to a workbook.
//!
//! Each says what was there and what is there now, so that it turns into
//! the change that takes it back, and is refused by a workbook it does not
//! fit. None is bigger than what it changes: moving cells about is one
//! small step however many there are, see [`Rearrange`].

use crate::attribute::ObjectAttribute;
use crate::changes::Changes;
use crate::rearrange::{Follow, Rearrange};
use crate::settings::SheetSetting;
use crate::trail::Change;
use crate::{
    Cell, CellContent, CellRange, CellRef, CellStyle, Cells, DefinedName, EditError, MAX_COLS,
    MAX_ROWS, Object, ObjectId, Sheet, SheetId, StyleId, Workbook,
};
use kernova_document::{ImageData, ImageId, Metadata};
use kernova_history::{Attribute, Change as Setting};
use kernova_shapes::TextDelta;
use kernova_theme::Theme;

/// What an edit changes about one cell. A place without a cell is one that
/// is empty and has the first style.
#[derive(Clone, Debug, PartialEq)]
pub struct CellChange {
    pub sheet: SheetId,
    pub at: CellRef,
    pub content: Option<ContentChange>,
    pub style: Option<(StyleId, StyleId)>,
}

/// How what a cell holds changes.
#[derive(Clone, Debug, PartialEq)]
pub enum ContentChange {
    Set {
        old: CellContent,
        new: CellContent,
    },
    /// Another text for the same formula, which keeps the value it had.
    Text {
        old: String,
        new: String,
    },
}

/// The sheets there are, and their order.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetList {
    pub old: Vec<SheetId>,
    pub new: Vec<SheetId>,
    /// Those only `old` has, as they are when they go.
    pub removed: Vec<Sheet>,
    /// Those only `new` has.
    pub added: Vec<Sheet>,
}

/// A change to a workbook that can be undone.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Sets cells, one after the other.
    Cells(Vec<CellChange>),
    /// Moves cells: rows and columns put in or taken out, a sort, a cut and
    /// paste. It takes nothing away: rows go once they are empty.
    Rearrange(Box<Rearrange>),
    /// One of a sheet's settings.
    Set {
        sheet: SheetId,
        old: SheetSetting,
        new: SheetSetting,
    },
    /// A sheet gets another name, and with it every formula that has it.
    Rename {
        sheet: SheetId,
        old: String,
        new: String,
    },
    Sheets(Box<SheetList>),
    /// Puts an object over a sheet's cells (`old` is `None`), takes one off
    /// or changes it.
    Object {
        sheet: SheetId,
        old: Option<Box<Object>>,
        new: Option<Box<Object>>,
    },
    /// Changes a setting of an object.
    SetObject {
        sheet: SheetId,
        object: ObjectId,
        change: Box<Setting<ObjectAttribute>>,
    },
    /// Changes the text of a shape.
    ObjectText {
        sheet: SheetId,
        object: ObjectId,
        delta: TextDelta,
    },
    /// Keeps a picture for objects to show, or lets go of one that none
    /// shows.
    SetImage {
        id: ImageId,
        old: Option<Box<ImageData>>,
        new: Option<Box<ImageData>>,
    },
    /// Puts a style in at a place in the list of styles. Those after it
    /// move up, and so do the ids of the cells that have them.
    AddStyle {
        id: StyleId,
        style: Box<CellStyle>,
    },
    /// Takes a style out that no cell has.
    RemoveStyle {
        id: StyleId,
        style: Box<CellStyle>,
    },
    SetActive {
        old: SheetId,
        new: SheetId,
    },
    SetMeta {
        old: Box<Metadata>,
        new: Box<Metadata>,
    },
    SetTheme {
        old: Box<Theme>,
        new: Box<Theme>,
    },
    /// Defines (`new` is `Some`) or removes a name, by the name in upper
    /// case.
    SetName {
        key: String,
        old: Option<DefinedName>,
        new: Option<DefinedName>,
    },
}

impl ContentChange {
    pub fn inverted(&self) -> Self {
        match self {
            ContentChange::Set { old, new } => ContentChange::Set {
                old: new.clone(),
                new: old.clone(),
            },
            ContentChange::Text { old, new } => ContentChange::Text {
                old: new.clone(),
                new: old.clone(),
            },
        }
    }
}

impl CellChange {
    /// What turns one cell into another, if they differ.
    pub(crate) fn between(
        sheet: SheetId,
        at: CellRef,
        old: Option<&Cell>,
        new: &Cell,
    ) -> Option<Self> {
        let empty = Cell::default();
        let old = old.unwrap_or(&empty);
        let change = CellChange {
            sheet,
            at,
            content: (old.content != new.content).then(|| ContentChange::Set {
                old: old.content.clone(),
                new: new.content.clone(),
            }),
            style: (old.style != new.style).then_some((old.style, new.style)),
        };
        (change.content.is_some() || change.style.is_some()).then_some(change)
    }

    /// A formula with another text.
    pub(crate) fn text(sheet: SheetId, at: CellRef, old: &str, new: String) -> Self {
        CellChange {
            sheet,
            at,
            content: Some(ContentChange::Text {
                old: old.to_owned(),
                new,
            }),
            style: None,
        }
    }

    pub fn inverted(&self) -> Self {
        CellChange {
            sheet: self.sheet,
            at: self.at,
            content: self.content.as_ref().map(ContentChange::inverted),
            style: self.style.map(|(old, new)| (new, old)),
        }
    }

    /// Makes the change to a sheet's cells, if it fits what is there.
    pub(crate) fn make(&self, cells: &mut Cells) -> bool {
        let there = cells.get(&self.at);
        let empty = Cell::default();
        let cell = there.unwrap_or(&empty);
        let fits = match &self.content {
            None => true,
            Some(ContentChange::Set { old, .. }) => same_content(&cell.content, old),
            Some(ContentChange::Text { old, .. }) => cell.formula_text() == Some(old),
        };
        if !fits || self.style.is_some_and(|(old, _)| cell.style != old) {
            return false;
        }
        let change = |cell: &mut Cell| {
            match &self.content {
                None => {}
                Some(ContentChange::Set { new, .. }) => cell.content.clone_from(new),
                Some(ContentChange::Text { new, .. }) => {
                    if let CellContent::Formula { text, .. } = &mut cell.content {
                        text.clone_from(new);
                    }
                }
            }
            if let Some((_, new)) = self.style {
                cell.style = new;
            }
            cell.is_blank()
        };
        if there.is_none() {
            let mut cell = empty;
            if !change(&mut cell) {
                cells.insert(self.at, cell);
            }
        } else if cells.update(&self.at, change) == Some(true) {
            cells.remove(&self.at);
        }
        true
    }
}

impl SheetList {
    pub fn inverted(&self) -> Self {
        SheetList {
            old: self.new.clone(),
            new: self.old.clone(),
            removed: self.added.clone(),
            added: self.removed.clone(),
        }
    }
}

impl Step {
    pub fn inverted(&self) -> Step {
        match self {
            Step::Cells(cells) => {
                Step::Cells(cells.iter().rev().map(CellChange::inverted).collect())
            }
            Step::Rearrange(change) => Step::Rearrange(Box::new(change.inverted())),
            Step::Set { sheet, old, new } => Step::Set {
                sheet: *sheet,
                old: new.clone(),
                new: old.clone(),
            },
            Step::Rename { sheet, old, new } => Step::Rename {
                sheet: *sheet,
                old: new.clone(),
                new: old.clone(),
            },
            Step::Sheets(list) => Step::Sheets(Box::new(list.inverted())),
            Step::Object { sheet, old, new } => Step::Object {
                sheet: *sheet,
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetObject {
                sheet,
                object,
                change,
            } => Step::SetObject {
                sheet: *sheet,
                object: *object,
                change: Box::new((**change).clone().inverted()),
            },
            Step::ObjectText {
                sheet,
                object,
                delta,
            } => Step::ObjectText {
                sheet: *sheet,
                object: *object,
                delta: delta.inverted(),
            },
            Step::SetImage { id, old, new } => Step::SetImage {
                id: *id,
                old: new.clone(),
                new: old.clone(),
            },
            Step::AddStyle { id, style } => Step::RemoveStyle {
                id: *id,
                style: style.clone(),
            },
            Step::RemoveStyle { id, style } => Step::AddStyle {
                id: *id,
                style: style.clone(),
            },
            Step::SetActive { old, new } => Step::SetActive {
                old: *new,
                new: *old,
            },
            Step::SetMeta { old, new } => Step::SetMeta {
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetTheme { old, new } => Step::SetTheme {
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetName { key, old, new } => Step::SetName {
                key: key.clone(),
                old: new.clone(),
                new: old.clone(),
            },
        }
    }
}

/// Puts a step at the end of others, as a part of the last one where it can
/// be.
pub(crate) fn push_joined(steps: &mut Vec<Step>, step: Step) {
    let is_nothing = match (steps.last_mut(), step) {
        (Some(Step::Cells(cells)), Step::Cells(more)) => {
            cells.extend(more);
            false
        }
        (
            Some(Step::ObjectText { object, delta, .. }),
            Step::ObjectText {
                object: same,
                delta: next,
                ..
            },
        ) if *object == same => {
            *delta = delta.then(&next);
            delta.is_empty()
        }
        (
            Some(Step::SetObject { object, change, .. }),
            Step::SetObject {
                object: same,
                change: next,
                ..
            },
        ) if *object == same && change.new.is_same_setting(&next.new) && !change.new.is_list() => {
            change.new = next.new;
            change.old == change.new
        }
        (_, step) => {
            steps.push(step);
            false
        }
    };
    if is_nothing {
        steps.pop();
    }
}

/// Whether two cells hold the same, whatever values their formulas last
/// gave.
pub(crate) fn same_content(a: &CellContent, b: &CellContent) -> bool {
    match (a, b) {
        (
            CellContent::Formula {
                text: x, fills: a, ..
            },
            CellContent::Formula {
                text: y, fills: b, ..
            },
        ) => x == y && a == b,
        (x, y) => x == y,
    }
}

/// How the workbook's trail takes a step that moves cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Making {
    /// An edit being made.
    New,
    /// One recorded, or its inverse, being applied: it may take back what
    /// the trail says.
    Again,
}

impl Workbook {
    /// Applies steps in order, or none of them if one does not fit.
    pub(crate) fn apply_steps(
        &mut self,
        steps: &[Step],
        changes: &mut Changes,
    ) -> Result<(), EditError> {
        for (applied, step) in steps.iter().enumerate() {
            if let Err(error) = self.apply_step(step, Making::Again, changes) {
                self.rollback(&steps[..applied]);
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn rollback(&mut self, applied: &[Step]) {
        for step in applied.iter().rev() {
            self.apply_step(&step.inverted(), Making::Again, &mut Changes::default())
                .expect("the inverse of an applied step applies");
        }
    }

    fn at(&self, sheet: SheetId) -> Result<usize, EditError> {
        self.index_of(sheet).ok_or(EditError::SheetNotFound(sheet))
    }

    /// Makes a step, and notes in `changes` what formulas can tell of it.
    pub(crate) fn apply_step(
        &mut self,
        step: &Step,
        making: Making,
        changes: &mut Changes,
    ) -> Result<(), EditError> {
        match step {
            Step::Cells(cells) => {
                self.set_cells(cells)?;
                changes.set_cells(cells);
            }
            Step::Rearrange(change) => {
                self.rearrange(change, changes)?;
                if self.source.is_some() {
                    let (change, id) = (change.change.clone(), change.id);
                    match making {
                        Making::New => self.trail.push(change, id),
                        Making::Again => self.trail.push_again(change, id),
                    }
                }
            }
            Step::Set { sheet, old, new } => {
                let index = self.at(*sheet)?;
                let props = &mut self.sheets[index].props;
                if !old.is_same_setting(new) || old.of(props) != *old {
                    return Err(EditError::Mismatch);
                }
                if let SheetSetting::Merged(range, true) = new
                    && props.merges.iter().any(|other| other.intersects(range))
                {
                    return Err(EditError::Mismatch);
                }
                new.put(props);
                changes.set(*sheet, old, new);
            }
            Step::Rename { sheet, old, new } => {
                let index = self.at(*sheet)?;
                let taken = self.sheet_by_name(new).is_some_and(|s| s.id != *sheet);
                if self.sheets[index].props.name != *old || taken {
                    return Err(EditError::Mismatch);
                }
                self.sheets[index].props.name.clone_from(new);
                self.follow(&Follow::Name { old, new }, changes);
                changes.renamed(*sheet);
            }
            Step::Sheets(list) => {
                self.set_sheets(list)?;
                changes.set_sheets(list);
            }
            Step::Object { sheet, old, new } => {
                self.set_object(*sheet, old.as_deref(), new.as_deref())?;
            }
            Step::SetObject {
                sheet,
                object,
                change,
            } => {
                let known = |image: &ImageId| self.images.contains_key(image);
                if !change.new.images().iter().all(known) {
                    return Err(EditError::Mismatch);
                }
                self.change_object(*sheet, *object, |object| object.make(change))?;
            }
            Step::ObjectText {
                sheet,
                object,
                delta,
            } => {
                self.change_object(*sheet, *object, |object| object.make_text(delta))?;
            }
            Step::SetImage { id, old, new } => {
                self.set_image(*id, old.as_deref(), new.as_deref())?;
            }
            Step::AddStyle { id, style } => {
                let at = id.0 as usize;
                if at == 0 || at > self.styles.len() {
                    return Err(EditError::Mismatch);
                }
                let last = at == self.styles.len();
                self.styles.insert(at, (**style).clone());
                if !last {
                    self.restyle(|style| style + u32::from(style >= id.0));
                }
            }
            Step::RemoveStyle { id, style } => {
                let at = id.0 as usize;
                let last = at + 1 == self.styles.len();
                if at == 0 || self.styles.get(at) != Some(style) {
                    return Err(EditError::Mismatch);
                }
                let used = |sheet: &Sheet| sheet.cells.values().any(|cell| cell.style == *id);
                if !last && self.sheets.iter().any(used) {
                    return Err(EditError::Mismatch);
                }
                self.styles.remove(at);
                if !last {
                    self.restyle(|style| style - u32::from(style > id.0));
                }
            }
            Step::SetActive { old, new } => {
                // Whether the sheet is there shows once every step is made.
                if self.active != *old {
                    return Err(EditError::Mismatch);
                }
                self.active = *new;
            }
            Step::SetMeta { old, new } => {
                if self.meta != **old {
                    return Err(EditError::Mismatch);
                }
                self.meta = (**new).clone();
            }
            Step::SetTheme { old, new } => {
                if self.theme != **old {
                    return Err(EditError::Mismatch);
                }
                self.theme = (**new).clone();
            }
            Step::SetName { key, old, new } => {
                if self.names.get(key) != old.as_ref() {
                    return Err(EditError::Mismatch);
                }
                match new {
                    Some(defined) => self.names.insert(key.clone(), defined.clone()),
                    None => self.names.remove(key),
                };
                changes.names = true;
            }
        }
        self.resolve_colors_of(step);
        Ok(())
    }

    fn restyle(&mut self, f: impl Fn(u32) -> u32) {
        for sheet in &mut self.sheets {
            sheet.cells.restyle(&f);
        }
    }

    fn set_cells(&mut self, changes: &[CellChange]) -> Result<(), EditError> {
        for (done, change) in changes.iter().enumerate() {
            let index = self.index_of(change.sheet);
            let made = index.is_some_and(|index| change.make(&mut self.sheets[index].cells));
            if !made {
                let undone = changes[..done].iter().rev().map(CellChange::inverted);
                let undone: Vec<_> = undone.collect();
                self.set_cells(&undone)
                    .expect("cells just set can be set back");
                return Err(match index {
                    Some(_) => EditError::Mismatch,
                    None => EditError::SheetNotFound(change.sheet),
                });
            }
        }
        Ok(())
    }

    /// Lets every formula and name follow a change to where things are.
    fn follow(&mut self, follow: &Follow, changes: &mut Changes) {
        for sheet in &mut self.sheets {
            let id = sheet.id;
            sheet.reword(follow, Some(id), |at| changes.cells.push((id, at)));
        }
        for defined in self.names.values_mut() {
            if let Some(text) = follow.after(&defined.refers_to, None, None) {
                defined.refers_to = text;
                changes.names = true;
            }
        }
    }

    /// Moves the cells. What the change would take away must have gone
    /// before; see [`Workbook::clear_the_way`].
    fn rearrange(&mut self, step: &Rearrange, changes: &mut Changes) -> Result<(), EditError> {
        let (from, to) = step.change.sheets();
        let (fi, ti) = (self.at(from)?, self.at(to)?);
        if self.sheets[fi].name() != step.from || self.sheets[ti].name() != step.to {
            return Err(EditError::Mismatch);
        }
        match &step.change {
            Change::Shift { .. } => {
                self.sheets[fi].shift(step)?;
                changes.moved(&step.change);
                self.follow(&Follow::of(step), changes);
            }
            Change::Sort { .. } => {
                self.sheets[fi].sort(step)?;
                changes.moved(&step.change);
                let formulas = step.reworded.iter();
                let formulas = formulas.filter_map(|f| step.change.cell(from, f.at));
                changes.cells.extend(formulas);
            }
            Change::Move { range, at, .. } => {
                if !step.change.is_possible() {
                    return Err(EditError::Mismatch);
                }
                let (_, over) = step.change.landed().ok_or(EditError::Mismatch)?;
                let free = |place: CellRef| from == to && range.contains(place);
                let mut there = self.sheets[ti].cells.range(over);
                if there.any(|(place, _)| !free(place)) {
                    return Err(EditError::Mismatch);
                }
                drop(there);
                let rows = i64::from(at.row) - i64::from(range.start.row);
                let cols = i64::from(at.col) - i64::from(range.start.col);
                let follow = Follow::of(step);
                let mut moved = self.sheets[fi].cells.take(*range);
                changes.moved(&step.change);
                // Nobody knows yet what a sheet just put in has.
                let unknown = changes.sheets.added.contains(&from);
                for (at, cell) in &mut moved {
                    *at = at.offset(rows, cols).expect("a possible cut");
                    if unknown {
                        changes.cells.push((to, *at));
                    }
                    if let CellContent::Formula { text, .. } = &mut cell.content
                        && let Some(new) = follow.after(text, Some(from), Some(to))
                    {
                        *text = new;
                        changes.cells.push((to, *at));
                    }
                }
                self.follow(&follow, changes);
                self.sheets[ti].cells.extend(moved);
                self.move_merges(&step.change, fi, ti);
            }
        }
        Ok(())
    }

    /// Takes the merged ranges, comments and notes of a cut along.
    fn move_merges(&mut self, change: &Change, fi: usize, ti: usize) {
        let from = self.sheets[fi].id;
        let merges = std::mem::take(&mut self.sheets[fi].props.merges);
        for range in merges {
            let gone = crate::settings::follow_merge(change, from, range);
            let (sheet, range) = gone.unwrap_or((from, range));
            let index = if sheet == from { fi } else { ti };
            SheetSetting::Merged(range, true).put(&mut self.sheets[index].props);
        }
        // Those of the other sheet that the cut lands on are off already.
        for (_, setting) in self.sheets[fi].props.take_comments(from, change) {
            setting.put(&mut self.sheets[ti].props);
        }
    }

    fn set_sheets(&mut self, list: &SheetList) -> Result<(), EditError> {
        let now = self.sheets.iter().map(Sheet::id);
        if !now.eq(list.old.iter().copied()) || list.new.is_empty() {
            return Err(EditError::Mismatch);
        }
        let has = |ids: &[SheetId], id: SheetId| ids.iter().filter(|other| **other == id).count();
        let known = |id: &SheetId| {
            let added = list.added.iter().filter(|sheet| sheet.id == *id).count();
            has(&list.new, *id) == 1 && has(&list.old, *id) + added == 1
        };
        let removed = |sheet: &Sheet| {
            has(&list.old, sheet.id) == 1
                && has(&list.new, sheet.id) == 0
                && self
                    .sheet(sheet.id)
                    .is_some_and(|there| there.is_input(sheet))
        };
        let stay = list
            .old
            .iter()
            .filter(|id| has(&list.new, **id) == 1)
            .count();
        if !list.new.iter().all(known)
            || !list.removed.iter().all(removed)
            || stay + list.removed.len() != list.old.len()
        {
            return Err(EditError::Mismatch);
        }
        let mut all = std::mem::take(&mut self.sheets);
        all.extend(list.added.iter().cloned());
        for id in &list.new {
            let index = all.iter().position(|sheet| sheet.id == *id);
            self.sheets
                .push(all.swap_remove(index.expect("checked above")));
        }
        let ids = list.new.iter().map(|id| id.0).max().unwrap_or(0);
        self.next_sheet_id = self.next_sheet_id.max(ids + 1);
        let objects = list.added.iter().flat_map(|sheet| sheet.objects.0.keys());
        let ids = objects.map(|id| id.0).max().unwrap_or(0);
        self.next_object_id = self.next_object_id.max(ids + 1);
        Ok(())
    }
}

impl Sheet {
    /// Puts lines in or takes them out. Formulas follow separately.
    fn shift(&mut self, step: &Rearrange) -> Result<(), EditError> {
        let &Change::Shift {
            rows, at, count, ..
        } = &step.change
        else {
            return Err(EditError::Mismatch);
        };
        let max = if rows { MAX_ROWS } else { MAX_COLS };
        let lines = u32::try_from(count.unsigned_abs()).unwrap_or(u32::MAX);
        if lines == 0 || at >= max || lines > max || (count < 0 && at + lines > max) {
            return Err(EditError::Mismatch);
        }
        // The lines that go, or those pushed over the edge.
        let empty = if count < 0 { at } else { max - lines };
        let in_the_way = match rows {
            true => self.cells.any_in_rows(empty, lines),
            false => self.cells.any_in_columns(empty, lines),
        };
        if in_the_way {
            return Err(EditError::Mismatch);
        }
        match rows {
            true => self.cells.shift_rows(at, count),
            false => self.cells.shift_columns(at, count),
        }
        self.props.follow(self.id, &step.change);
        self.props.take_comments(self.id, &step.change);
        self.objects.follow(self.id, &step.change);
        Ok(())
    }

    fn sort(&mut self, step: &Rearrange) -> Result<(), EditError> {
        let Change::Sort {
            range,
            rows,
            places,
            ..
        } = &step.change
        else {
            return Err(EditError::Mismatch);
        };
        let fits = step.reworded.iter().all(|formula| {
            let there = self.cells.get(&formula.at).and_then(Cell::formula_text);
            range.contains(formula.at) && there == Some(&formula.old)
        });
        if !step.change.is_possible() || !fits {
            return Err(EditError::Mismatch);
        }
        for formula in &step.reworded {
            self.cells.update(&formula.at, |cell| {
                if let CellContent::Formula { text, .. } = &mut cell.content {
                    text.clone_from(&formula.new);
                }
            });
        }
        self.props.take_comments(self.id, &step.change);
        self.cells.reorder(*range, *rows, places);
        Ok(())
    }

    /// Makes a change to a sheet by itself, such as one that is taken out,
    /// if the change is only about it. Gives `false` for a cut to or from
    /// another sheet.
    pub(crate) fn rearrange(&mut self, step: &Rearrange) -> bool {
        let own = Some(self.id);
        if step.change.sheets() != (self.id, self.id) {
            return false;
        }
        match &step.change {
            Change::Shift { .. } if self.shift(step).is_ok() => {}
            Change::Sort { .. } => return self.sort(step).is_ok(),
            _ => return false,
        }
        self.reword(&Follow::of(step), own, |_| {});
        true
    }

    /// Lets the sheet's formulas follow a change, those of its objects
    /// among them, and tells which cells do.
    pub(crate) fn reword(
        &mut self,
        follow: &Follow,
        own: Option<SheetId>,
        mut tell: impl FnMut(CellRef),
    ) {
        self.cells.rewrite_formulas(|at, text| {
            let new = follow.after(text, own, own)?;
            tell(at);
            Some(new)
        });
        for object in self.objects.0.values_mut() {
            object.each_formula(&mut |formula| {
                if let Some(new) = follow.after(formula, own, own) {
                    *formula = new;
                }
            });
        }
    }

    /// Whether both have the same input, whatever their formulas last gave.
    pub(crate) fn is_input(&self, other: &Sheet) -> bool {
        self.id == other.id
            && self.props == other.props
            && self.objects == other.objects
            && self.cells.len() == other.cells.len()
            && self
                .cells
                .iter()
                .zip(other.cells.iter())
                .all(|((at, one), (other_at, other))| {
                    at == other_at
                        && one.style == other.style
                        && same_content(&one.content, &other.content)
                })
    }
}

/// The range of whole rows or columns a change puts in or takes out.
pub(crate) fn lines(rows: bool, at: u32, count: u32) -> CellRange {
    let last = at + count - 1;
    if rows {
        CellRange::new(CellRef::new(at, 0), CellRef::new(last, MAX_COLS - 1))
    } else {
        CellRange::new(CellRef::new(0, at), CellRef::new(MAX_ROWS - 1, last))
    }
}
