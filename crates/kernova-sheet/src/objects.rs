//! The objects of a workbook's sheets: finding them, and changing them.

use crate::attribute::object_steps;
use crate::object::{Anchor, Corner, Object, ObjectId, ObjectKind};
use crate::rearrange::{Follow, Rearrange};
use crate::step::Step;
use crate::trail::Change;
use crate::{CellRange, CellRef, EditError, Sheet, SheetId, Tx, Workbook};
use kernova_document::{ImageData, ImageId};
use kernova_drawing::style::Fill;
use kernova_shapes::image_of;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::discriminant;
use std::sync::Arc;

/// The objects of a sheet by their ids; a file lists them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Objects(pub BTreeMap<ObjectId, Object>);

impl Objects {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Lets the objects of a sheet follow lines put in or taken out. What
    /// does not come along has been taken off before.
    pub fn follow(&mut self, sheet: SheetId, change: &Change) {
        self.0 = std::mem::take(&mut self.0)
            .into_iter()
            .filter_map(|(id, object)| Some((id, object.follow(sheet, change)?)))
            .collect();
    }
}

impl Serialize for Objects {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.values())
    }
}

impl<'de> Deserialize<'de> for Objects {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let list = Vec::<Object>::deserialize(deserializer)?;
        Ok(Objects(
            list.into_iter().map(|object| (object.id, object)).collect(),
        ))
    }
}

/// An object next to a change its formulas and its place follow.
#[derive(Clone, Debug)]
pub(crate) struct Traced {
    /// What it must be before the change for nothing to be lost by it;
    /// `None` if it must go.
    pub before: Option<Object>,
    pub after: Option<Object>,
    /// Whether something is lost, and it is not only written otherwise.
    pub lossy: bool,
}

/// An object of the sheet `on` before and after a change that formulas
/// follow.
pub(crate) fn trace(object: &Object, on: SheetId, follows: &[Follow]) -> Traced {
    let own = Some(on);
    let (mut before, mut after) = (object.clone(), object.clone());
    let mut lossy = false;
    for follow in follows {
        let mut firsts = Vec::new();
        after.each_formula(&mut |formula| {
            let traced = follow.trace(formula, own, own);
            lossy |= traced.lossy;
            firsts.push(traced.before);
            if let Some(text) = traced.after {
                *formula = text;
            }
        });
        let mut firsts = firsts.into_iter();
        // Of several sheets that go, each takes what points to it.
        before.each_formula(&mut |formula| {
            if let Some(text) = firsts.next().flatten() {
                *formula = text;
            }
        });
    }
    Traced {
        before: Some(before),
        after: Some(after),
        lossy,
    }
}

/// The same for a change that moves cells, which can move the object too.
pub(crate) fn trace_moved(object: &Object, on: SheetId, step: &Rearrange) -> Traced {
    let mut traced = trace(object, on, &[Follow::of(step)]);
    let moved = |object: Option<Object>, change: &Change| object?.follow(on, change);
    let gone = Traced {
        before: None,
        after: None,
        lossy: true,
    };
    let Some(after) = moved(traced.after.take(), &step.change) else {
        return gone;
    };
    // Back from there it must be where it was.
    let Some(back) = after.follow(on, &step.change.inverted()) else {
        return gone;
    };
    if back.anchor != object.anchor {
        traced.lossy = true;
        if let Some(before) = &mut traced.before {
            before.anchor = back.anchor;
        }
    }
    traced.after = Some(after);
    traced
}

impl Sheet {
    /// The objects over the cells, from back to front.
    pub fn objects(&self) -> Vec<&Object> {
        let mut objects: Vec<&Object> = self.objects.0.values().collect();
        objects.sort_by_key(|object| (object.layer, object.id));
        objects
    }

    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.objects.0.get(&id)
    }

    /// The objects that lie on the cells of a range and nowhere else, which
    /// Excel cuts, copies and sorts with them.
    pub(crate) fn objects_within(&self, range: CellRange) -> Vec<(&Object, CellRange)> {
        let within = |under: &CellRange| range.contains(under.start) && range.contains(under.end);
        self.objects
            .0
            .values()
            .filter_map(|object| Some((object, self.cells_under(&object.anchor)?)))
            .filter(|(_, under)| within(under))
            .collect()
    }
}

impl Workbook {
    /// The object with an id, and the sheet it is on.
    pub fn object(&self, id: ObjectId) -> Option<(&Sheet, &Object)> {
        self.sheets
            .iter()
            .find_map(|sheet| Some((sheet, sheet.object(id)?)))
    }

    /// The pictures that objects show, each kept once.
    pub fn images(&self) -> &BTreeMap<ImageId, ImageData> {
        &self.images
    }

    pub fn image(&self, id: ImageId) -> Option<&ImageData> {
        self.images.get(&id)
    }

    /// Sets a picture's encoded data, which JSON leaves out: file formats
    /// store it beside the JSON and put it back after reading.
    pub fn set_image_bytes(&mut self, id: ImageId, bytes: impl Into<Arc<[u8]>>) {
        if let Some(image) = self.images.get_mut(&id) {
            image.bytes = bytes.into();
        }
    }

    /// The pictures some object shows.
    pub fn referenced_images(&self) -> BTreeSet<ImageId> {
        let objects = self
            .sheets
            .iter()
            .flat_map(|sheet| sheet.objects.0.values());
        objects.flat_map(Object::images).collect()
    }

    /// The workbook without the pictures that no object shows, which undo
    /// may still need but a file does not.
    pub fn without_unused(&self) -> Workbook {
        let used = self.referenced_images();
        let mut workbook = self.clone();
        workbook.images.retain(|id, _| used.contains(id));
        workbook
    }

    /// Puts an object on a sheet, or takes one off.
    pub(crate) fn set_object(
        &mut self,
        sheet: SheetId,
        old: Option<&Object>,
        new: Option<&Object>,
    ) -> Result<(), EditError> {
        let index = self
            .index_of(sheet)
            .ok_or(EditError::SheetNotFound(sheet))?;
        let id = match (old, new) {
            (Some(one), None) | (None, Some(one)) => one.id,
            _ => return Err(EditError::Mismatch),
        };
        let there = self.object(id).map(|(on, object)| (on.id, object));
        if there != old.map(|old| (sheet, old)) {
            return Err(EditError::Mismatch);
        }
        if let Some(new) = new {
            let known = |image| self.images.contains_key(&image);
            if !new.images().into_iter().all(known) {
                return Err(EditError::Mismatch);
            }
        }
        let objects = &mut self.sheets[index].objects.0;
        match new {
            Some(new) => objects.insert(id, new.clone()),
            None => objects.remove(&id),
        };
        self.next_object_id = self.next_object_id.max(id.0 + 1);
        Ok(())
    }

    /// Makes a change to an object, which gives `false` if it does not fit.
    pub(crate) fn change_object(
        &mut self,
        sheet: SheetId,
        id: ObjectId,
        change: impl FnOnce(&mut Object) -> bool,
    ) -> Result<(), EditError> {
        let index = self
            .index_of(sheet)
            .ok_or(EditError::SheetNotFound(sheet))?;
        let object = self.sheets[index].objects.0.get_mut(&id);
        match object.is_some_and(change) {
            true => Ok(()),
            false => Err(EditError::Mismatch),
        }
    }

    /// Makes the objects of a file ones that edits could have left: ids that
    /// no two have, pictures that are there, and nothing kept of cells.
    pub(crate) fn repair_objects(&mut self) {
        let mut next = 1
            + (self.sheets.iter())
                .flat_map(|sheet| sheet.objects.0.keys().map(|id| id.0))
                .max()
                .unwrap_or(0);
        let mut taken = BTreeSet::new();
        for index in 0..self.sheets.len() {
            let on = self.sheets[index].id;
            let notes = &mut self.sheets[index].props.notes;
            notes.values_mut().for_each(crate::Note::repair);
            let objects = std::mem::take(&mut self.sheets[index].objects.0);
            let mut sound = BTreeMap::new();
            for mut object in objects.into_values() {
                object.repair();
                let known = |image: &ImageId| self.images.contains_key(image);
                if object
                    .picture()
                    .is_some_and(|picture| !known(&picture.image))
                {
                    continue;
                }
                object.each_fill(&mut |fill| {
                    if image_of(fill).is_some_and(|image| !known(&image)) {
                        *fill = Fill::None;
                    }
                });
                if !taken.insert(object.id) {
                    object.id = ObjectId(next);
                    next += 1;
                    taken.insert(object.id);
                }
                self.forget_shown(&mut object, on);
                sound.insert(object.id, object);
            }
            self.sheets[index].objects.0 = sound;
        }
        self.next_object_id = self.next_object_id.max(next);
    }

    /// Keeps a picture's data, or lets go of it.
    pub(crate) fn set_image(
        &mut self,
        id: ImageId,
        old: Option<&ImageData>,
        new: Option<&ImageData>,
    ) -> Result<(), EditError> {
        if self.images.get(&id) != old || (new.is_none() && self.referenced_images().contains(&id))
        {
            return Err(EditError::Mismatch);
        }
        match new {
            Some(new) => self.images.insert(id, new.clone()),
            None => self.images.remove(&id),
        };
        Ok(())
    }
}

/// Where to put an object among those in front of it and behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrange {
    /// 置于顶层.
    ToFront,
    /// 上移一层.
    Forward,
    /// 下移一层.
    Backward,
    /// 置于底层.
    ToBack,
}

impl Tx<'_> {
    fn put_object(
        &mut self,
        sheet: SheetId,
        old: Option<Object>,
        new: Option<Object>,
    ) -> Result<(), EditError> {
        for step in object_steps(sheet, old.as_ref(), new.as_ref()) {
            self.push(step)?;
        }
        Ok(())
    }

    fn found(&self, id: ObjectId) -> Result<(SheetId, Object), EditError> {
        let (sheet, object) = self
            .workbook()
            .object(id)
            .ok_or(EditError::ObjectNotFound(id))?;
        Ok((sheet.id(), object.clone()))
    }

    /// Whether an object is as the workbook can have it.
    fn check_object(&self, object: &Object) -> Result<(), EditError> {
        object.check()?;
        let known = |id: &ImageId| self.workbook().image(*id).is_some();
        match object.images().iter().find(|id| !known(id)) {
            Some(missing) => Err(EditError::UnknownImage(*missing)),
            None => Ok(()),
        }
    }

    /// Puts an object over the cells of a sheet, in front of the others,
    /// and gives its id. One without a name gets one of its kind, such as
    /// `图表 1`.
    pub fn add_object(
        &mut self,
        sheet: SheetId,
        mut object: Object,
    ) -> Result<ObjectId, EditError> {
        let book = self.workbook();
        let on = book.sheet(sheet).ok_or(EditError::SheetNotFound(sheet))?;
        object.id = ObjectId(book.next_object_id);
        object.layer = on.objects().last().map_or(0, |last| last.layer + 1);
        if object.name.trim().is_empty() {
            object.name = free_name(on, &object.kind);
        }
        object.normalize();
        book.forget_shown(&mut object, sheet);
        self.check_object(&object)?;
        let id = object.id;
        self.put_object(sheet, None, Some(object))?;
        Ok(id)
    }

    pub fn remove_object(&mut self, id: ObjectId) -> Result<(), EditError> {
        let (sheet, object) = self.found(id)?;
        self.put_object(sheet, Some(object), None)
    }

    /// Changes an object. What `change` leaves must still be an object the
    /// workbook can have.
    pub fn update_object(
        &mut self,
        id: ObjectId,
        change: impl FnOnce(&mut Object) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let (sheet, old) = self.found(id)?;
        let mut new = old.clone();
        change(&mut new)?;
        new.id = id;
        if discriminant(&old.kind) != discriminant(&new.kind) {
            return Err(EditError::Invalid(
                "图表、形状和图片不能互相变成对方，请删掉再插入。",
            ));
        }
        new.normalize();
        self.workbook().forget_shown(&mut new, sheet);
        self.check_object(&new)?;
        self.put_object(sheet, Some(old), Some(new))
    }

    /// Puts an object in front of others or behind them.
    pub fn arrange_object(&mut self, id: ObjectId, to: Arrange) -> Result<(), EditError> {
        let (sheet, _) = self.found(id)?;
        let on = self.workbook().sheet(sheet).expect("found on it");
        let mut order: Vec<ObjectId> = on.objects().iter().map(|object| object.id).collect();
        let at = order.iter().position(|other| *other == id).expect("on it");
        let place = match to {
            Arrange::ToFront => order.len() - 1,
            Arrange::Forward => (at + 1).min(order.len() - 1),
            Arrange::Backward => at.saturating_sub(1),
            Arrange::ToBack => 0,
        };
        if place == at {
            return Ok(());
        }
        order.remove(at);
        order.insert(place, id);
        let layer = |id: &ObjectId| on.object(*id).map_or(0, |object| object.layer);
        // One end, or a gap between two neighbours, moves no other object.
        let (below, above) = (
            place.checked_sub(1).map(|under| layer(&order[under])),
            order.get(place + 1).map(layer),
        );
        let free = match (below, above) {
            (Some(below), None) => Some(below + 1),
            (None, Some(above)) => Some(above - 1),
            (Some(below), Some(above)) if above - below > 1 => Some(below + 1),
            _ => None,
        };
        let layers: Vec<(ObjectId, i64)> = match free {
            Some(layer) => vec![(id, layer)],
            None => order.iter().copied().zip(0..).collect(),
        };
        for (id, layer) in layers {
            self.update_object(id, |object| {
                object.layer = layer;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Keeps a picture for objects to show, and gives its id: that of the
    /// same picture if it is there already.
    pub fn add_image(&mut self, image: ImageData) -> Result<ImageId, EditError> {
        let images = self.workbook().images();
        if let Some((id, _)) = images.iter().find(|(_, there)| **there == image) {
            return Ok(*id);
        }
        let id = ImageId(images.keys().next_back().map_or(1, |id| id.0 + 1));
        self.push(Step::SetImage {
            id,
            old: None,
            new: Some(Box::new(image)),
        })?;
        Ok(id)
    }

    /// Moves the objects within a range as a sort moves its lines: those
    /// that lie in one line go with it.
    pub(crate) fn sort_objects(&mut self, change: &Change) -> Result<(), EditError> {
        let Change::Sort {
            sheet, range, rows, ..
        } = change
        else {
            return Ok(());
        };
        let on = self.workbook().sheet(*sheet).expect("a sheet just sorted");
        let mut moved = Vec::new();
        for (object, under) in on.objects_within(*range) {
            let one_line = match rows {
                true => under.start.row == under.end.row,
                false => under.start.col == under.end.col,
            };
            if let Some((_, to)) = change.cell(*sheet, under.start).filter(|_| one_line) {
                let mut new = object.clone();
                new.anchor = moved_by(&object.anchor, under.start, to);
                moved.push((object.clone(), new));
            }
        }
        for (old, new) in moved {
            self.put_object(*sheet, Some(old), Some(new))?;
        }
        Ok(())
    }

    /// Takes the objects within a range along to where it was cut and
    /// pasted.
    pub(crate) fn move_objects(
        &mut self,
        from: SheetId,
        range: CellRange,
        to: SheetId,
        at: CellRef,
    ) -> Result<(), EditError> {
        for (old, new) in self.objects_carried(from, range, at)? {
            if from == to {
                self.put_object(from, Some(old), Some(new))?;
            } else {
                self.put_object(from, Some(old), None)?;
                self.put_object(to, None, Some(new))?;
            }
        }
        Ok(())
    }

    /// Copies the objects within a range to where it is pasted.
    pub(crate) fn copy_objects(
        &mut self,
        from: SheetId,
        range: CellRange,
        to: SheetId,
        at: CellRef,
    ) -> Result<(), EditError> {
        for (_, new) in self.objects_carried(from, range, at)? {
            self.add_object(
                to,
                Object {
                    name: String::new(),
                    ..new
                },
            )?;
        }
        Ok(())
    }

    /// The objects within a range, from back to front, and as they are with
    /// its top left corner at another cell.
    fn objects_carried(
        &self,
        from: SheetId,
        range: CellRange,
        at: CellRef,
    ) -> Result<Vec<(Object, Object)>, EditError> {
        let on = self
            .workbook()
            .sheet(from)
            .ok_or(EditError::SheetNotFound(from))?;
        let mut carried: Vec<(Object, Object)> = on
            .objects_within(range)
            .into_iter()
            .map(|(object, _)| {
                let mut new = object.clone();
                new.anchor = moved_by(&object.anchor, range.start, at);
                (object.clone(), new)
            })
            .collect();
        carried.sort_by_key(|(old, _)| (old.layer, old.id));
        Ok(carried)
    }
}

/// An anchor moved as the cell `from` is to `to`.
pub(crate) fn moved_by(anchor: &Anchor, from: CellRef, to: CellRef) -> Anchor {
    let rows = i64::from(to.row) - i64::from(from.row);
    let cols = i64::from(to.col) - i64::from(from.col);
    let moved = |corner: &Corner| Corner {
        cell: corner.cell.offset(rows, cols).unwrap_or(corner.cell),
        ..*corner
    };
    match anchor {
        Anchor::Cells { from, to } => Anchor::Cells {
            from: moved(from),
            to: moved(to),
        },
        Anchor::Cell {
            from,
            width,
            height,
        } => Anchor::Cell {
            from: moved(from),
            width: *width,
            height: *height,
        },
        Anchor::Page { .. } => *anchor,
    }
}

/// The first name of a kind, such as `图表 1`, that no object of the sheet
/// has.
fn free_name(sheet: &Sheet, kind: &ObjectKind) -> String {
    let word = match kind {
        ObjectKind::Chart(_) => "图表",
        ObjectKind::Shape(shape) if shape.geometry.text_box => "文本框",
        ObjectKind::Shape(_) => "形状",
        ObjectKind::Picture(_) => "图片",
    };
    let taken = |name: &str| sheet.objects.0.values().any(|object| object.name == name);
    (1..)
        .map(|n| format!("{word} {n}"))
        .find(|name| !taken(name))
        .expect("some name is free")
}
