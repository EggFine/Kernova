//! Cutting, copying and pasting a sheet's objects, and pictures from other
//! programs.

use super::super::WorkbookWindow;
use super::super::grid::to_ref;
use super::{COPY_OFFSET, CopyObjects, CutObjects, DeleteObjects, DuplicateObjects, PasteObjects};
use super::{emu, put, sheet_frame};
use crate::frame_edit::{FrameBox, Pt};
use gpui_kit::*;
use kernova_sheet::{
    Anchor, Corner, Frame, ImageData, ImageId, Object, ObjectId, ObjectKind, Picture,
};
use std::collections::HashMap;

/// Objects cut or copied, for any workbook window to paste.
struct ObjectClipboard {
    /// With what their charts show, for a workbook without their cells.
    objects: Vec<(Object, Frame)>,
    images: HashMap<ImageId, ImageData>,
    /// The text put on the system's clipboard with them: while it is still
    /// there, a paste pastes these objects.
    text: String,
    /// The window they came from, and how many times they were pasted
    /// beside themselves: each copy goes a little further off.
    from: EntityId,
    beside: u32,
}

impl Global for ObjectClipboard {}

/// Whether what was last cut or copied is objects of a sheet.
fn copied_here(cx: &App) -> bool {
    let Some(copied) = cx.try_global::<ObjectClipboard>() else {
        return false;
    };
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .is_some_and(|text| text == copied.text)
}

/// A picture on the clipboard, copied in another program, with no text
/// beside it that would go into cells.
fn picture_copied(cx: &App) -> Option<ImageData> {
    let item = cx.read_from_clipboard()?;
    if item.text().is_some_and(|text| !text.is_empty()) {
        return None;
    }
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => ImageData::from_bytes(image.bytes()),
        _ => None,
    })
}

/// Whether a paste puts something over the cells rather than into them.
pub(in crate::workbook) fn on_clipboard(cx: &App) -> bool {
    copied_here(cx) || picture_copied(cx).is_some()
}

impl WorkbookWindow {
    pub(super) fn cut_objects(
        &mut self,
        _: &CutObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.put_objects_on_clipboard(cx) {
            self.delete_objects(&DeleteObjects, window, cx);
        }
    }

    pub(super) fn copy_objects(&mut self, _: &CopyObjects, _: &mut Window, cx: &mut Context<Self>) {
        self.put_objects_on_clipboard(cx);
    }

    fn put_objects_on_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        let chosen = self.chosen_objects(cx);
        let from = cx.entity_id();
        let grid = self.sheet_grid(cx);
        let (book, sheet) = (&grid.workbook, grid.current_sheet());
        let mut objects = Vec::new();
        let mut images = HashMap::new();
        let ordered = sheet.objects().into_iter();
        for object in ordered.filter(|object| chosen.contains(&object.id)) {
            let mut copy = object.clone();
            // What it shows of the cells goes along.
            match &mut copy.kind {
                ObjectKind::Chart(chart) => book.fill_chart(chart, sheet.id()),
                ObjectKind::Shape(shape) => {
                    if let Some(shown) = book.shape_shown(object.id) {
                        shape.geometry = shown.into_owned();
                    }
                }
                ObjectKind::Picture(_) => {}
            }
            for id in object.images() {
                if let Some(image) = book.image(id) {
                    images.insert(id, image.clone());
                }
            }
            objects.push((copy, sheet.object_frame(object)));
        }
        if objects.is_empty() {
            return false;
        }
        let said = objects.iter().filter_map(|(object, _)| {
            let text = object.shape()?.geometry.text.plain_text();
            (!text.trim().is_empty()).then_some(text)
        });
        let mut text = said.collect::<Vec<_>>().join("\n");
        if text.is_empty() {
            let names = objects.iter().map(|(object, _)| object.name.as_str());
            text = names.collect::<Vec<_>>().join("\n");
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        cx.set_global(ObjectClipboard {
            objects,
            images,
            text,
            from,
            beside: 0,
        });
        true
    }

    /// Ctrl+V with objects selected, or once some were copied: beside what
    /// was copied, or at the cell selected.
    pub(in crate::workbook) fn paste_objects(
        &mut self,
        _: &PasteObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !copied_here(cx) {
            if let Some(picture) = picture_copied(cx) {
                self.insert_picture(picture, window, cx);
            }
            return;
        }
        let here = cx.entity_id();
        let at_cell = self.chosen_objects(cx).is_empty();
        let copied = cx.global_mut::<ObjectClipboard>();
        let home = copied.from == here;
        if !at_cell {
            copied.beside += 1;
        }
        let beside = f64::from(copied.beside) * COPY_OFFSET;
        let (objects, images) = (copied.objects.clone(), copied.images.clone());
        let by = match at_cell {
            false => (emu(beside), emu(beside)),
            true => {
                let (x, y) = self.active_corner(cx);
                let left = objects.iter().map(|(_, frame)| frame.x).min();
                let top = objects.iter().map(|(_, frame)| frame.y).min();
                (x - left.unwrap_or(0), y - top.unwrap_or(0))
            }
        };
        let objects = objects
            .into_iter()
            .map(|(mut object, frame)| {
                if !home {
                    object.detach();
                }
                let frame = Frame {
                    x: frame.x + by.0,
                    y: frame.y + by.1,
                    ..frame
                };
                (object, frame)
            })
            .collect();
        self.add_objects(objects, images, window, cx);
    }

    pub(super) fn duplicate_objects(
        &mut self,
        _: &DuplicateObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by = Pt::new(COPY_OFFSET, COPY_OFFSET);
        let items = self.chosen_items(cx);
        let frames: Vec<(u64, FrameBox)> = items
            .iter()
            .map(|item| (item.key, item.frame.moved(by)))
            .collect();
        self.add_copies_at(&frames, window, cx);
    }

    /// Puts copies of objects of the sheet in the frames given.
    pub(super) fn add_copies_at(
        &mut self,
        frames: &[(u64, FrameBox)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheet = self.sheet_grid(cx).current_sheet();
        let copies = frames.iter().filter_map(|(key, frame)| {
            let object = sheet.object(ObjectId(*key))?.clone();
            Some((object, sheet_frame(frame)))
        });
        let copies = copies.collect();
        self.add_objects(copies, HashMap::new(), window, cx);
    }

    /// Puts new objects on the sheet shown, in front, and selects them.
    /// `images` are the pictures they show, for a workbook without them.
    pub(in crate::workbook) fn add_objects(
        &mut self,
        objects: Vec<(Object, Frame)>,
        images: HashMap<ImageId, ImageData>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheet = self.sheet_grid(cx).current_sheet().clone();
        let added = self.edit_objects(window, cx, |tx| {
            let mut ids = HashMap::new();
            for (id, image) in images {
                ids.insert(id, tx.add_image(image)?);
            }
            let mut added = Vec::new();
            for (mut object, frame) in objects {
                object.swap_images(&ids);
                put(&sheet, &mut object, &frame);
                // A name of its own, as a new object gets.
                object.name.clear();
                added.push(tx.add_object(sheet.id(), object)?);
            }
            Ok(added)
        });
        if let Some(added) = added {
            self.choose_objects(added, window, cx);
        }
    }

    /// Puts a picture with its top left corner at the cell selected, at its
    /// own size.
    fn insert_picture(&mut self, image: ImageData, window: &mut Window, cx: &mut Context<Self>) {
        let (width, height) = image.natural_size();
        let size = |points: f32| (f64::from(points) * 12_700.0).round() as i64;
        let (x, y) = self.active_corner(cx);
        let frame = Frame::new(x, y, size(width), size(height));
        // Its number here; the workbook gives it its own.
        let id = ImageId(0);
        let anchor = Anchor::Cell {
            from: Default::default(),
            width: frame.width,
            height: frame.height,
        };
        let picture = Picture {
            crop: Default::default(),
            ..id.into()
        };
        let object = Object::new("", anchor, ObjectKind::Picture(Box::new(picture)));
        let images = HashMap::from([(id, image)]);
        self.add_objects(vec![(object, frame)], images, window, cx);
    }

    /// Where the top left corner of the active cell is on the sheet, in EMU.
    fn active_corner(&self, cx: &App) -> (i64, i64) {
        let active = self.grid.read(cx).selection().active();
        let cell = Corner {
            cell: to_ref(active),
            ..Default::default()
        };
        self.sheet_grid(cx).current_sheet().place_of(&cell)
    }
}
