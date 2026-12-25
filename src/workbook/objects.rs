//! What lies over a sheet's cells, charts, shapes and pictures, as Excel
//! handles it: a click selects one, Shift or Ctrl adds or takes one away,
//! a click on a cell or Esc lets go. Selected objects move by a drag or the
//! arrow keys (Ctrl for a pixel at a time), along one way with Shift, onto
//! the cells' edges with Alt, and leave a copy behind with Ctrl; their
//! handles resize them (Shift keeps the proportions, Ctrl the middle), the
//! round handle turns what can turn. Delete removes them; Ctrl+X, Ctrl+C,
//! Ctrl+V and Ctrl+D cut, copy, paste and duplicate them. Each is one step
//! to undo.
//!
//! In the chart selected a click picks one of its parts, see `parts`.
//!
//! The grid draws the cells and knows nothing of this: a layer over it
//! draws the objects, in each part of the grid that scrolls by itself, and
//! takes the pointer where one of them is.

mod clipboard;
mod drag;
mod layer;
mod pane;
mod parts;
#[cfg(test)]
mod tests;
mod trial;

use super::WorkbookWindow;
use crate::frame_edit::{FrameBox, Item, Kind, Preview, Pt};
pub(super) use clipboard::on_clipboard;
use drag::ObjectDrag;
use gpui_kit::*;
use kernova_chart::pick::Step;
use kernova_editor::fonts::FontBook;
use kernova_editor::sheet_view::SheetPictures;
use kernova_sheet::{
    Arrange, EMU_PER_PIXEL, EditError, Frame, Object, ObjectId, ObjectKind, Sheet, Tx,
};
use neo_ui::Toast;
pub(super) use pane::Pane;
use pane::ScrollBars;
use parts::{EnterPart, Parts, TypeInPart};
use std::cell::RefCell;
use std::rc::Rc;
pub(super) use trial::Trial;

actions!(
    kernova_workbook_objects,
    [
        ClearObjects,
        SelectAllObjects,
        NextObject,
        PreviousObject,
        DeleteObjects,
        CutObjects,
        CopyObjects,
        PasteObjects,
        DuplicateObjects,
        NudgeLeft,
        NudgeRight,
        NudgeUp,
        NudgeDown,
        NudgeLeftLittle,
        NudgeRightLittle,
        NudgeUpLittle,
        NudgeDownLittle
    ]
);

/// The sheet while objects over it are selected.
const OBJECTS: &str = "SheetObjects";

/// How far the arrow keys move objects, in pixels at 100%: Office's grid of
/// a twelfth of an inch, or with Ctrl one pixel.
const NUDGE: f64 = 8.0;
/// How far a copy put beside what it was copied from goes, so that it does
/// not hide it.
const COPY_OFFSET: f64 = 16.0;
pub(super) fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| match cfg!(target_os = "macos") {
        true => mac,
        false => other,
    };
    let on = Some(OBJECTS);
    cx.bind_keys([
        KeyBinding::new("escape", ClearObjects, on),
        KeyBinding::new(key("cmd-a", "ctrl-a"), SelectAllObjects, on),
        KeyBinding::new("enter", EnterPart, on),
        KeyBinding::new("f2", TypeInPart, on),
        KeyBinding::new("tab", NextObject, on),
        KeyBinding::new("shift-tab", PreviousObject, on),
        KeyBinding::new("delete", DeleteObjects, on),
        KeyBinding::new("backspace", DeleteObjects, on),
        KeyBinding::new(key("cmd-x", "ctrl-x"), CutObjects, on),
        KeyBinding::new(key("cmd-c", "ctrl-c"), CopyObjects, on),
        KeyBinding::new(key("cmd-v", "ctrl-v"), PasteObjects, on),
        KeyBinding::new(key("cmd-d", "ctrl-d"), DuplicateObjects, on),
        KeyBinding::new("left", NudgeLeft, on),
        KeyBinding::new("right", NudgeRight, on),
        KeyBinding::new("up", NudgeUp, on),
        KeyBinding::new("down", NudgeDown, on),
        KeyBinding::new(key("cmd-left", "ctrl-left"), NudgeLeftLittle, on),
        KeyBinding::new(key("cmd-right", "ctrl-right"), NudgeRightLittle, on),
        KeyBinding::new(key("cmd-up", "ctrl-up"), NudgeUpLittle, on),
        KeyBinding::new(key("cmd-down", "ctrl-down"), NudgeDownLittle, on),
    ]);
}

/// Which objects are selected, the drag under way, and what the window
/// keeps to draw them.
pub(super) struct Objects {
    chosen: Vec<ObjectId>,
    drag: Option<ObjectDrag>,
    preview: Option<Preview>,
    /// What is picked inside the chart selected.
    parts: Parts,
    /// A chart shown where it would go, before it is put in.
    pub(super) trial: Option<Trial>,
    /// Where the parts of the grid were last drawn.
    panes: Rc<RefCell<Vec<Pane>>>,
    bars: Rc<RefCell<ScrollBars>>,
    pictures: Rc<SheetPictures>,
    /// The state of the workbook the pictures were last brought up to.
    seen: Option<u64>,
    fonts: Rc<FontBook>,
    focus: FocusHandle,
}

impl Objects {
    pub(super) fn new(window: &Window, cx: &mut App) -> Self {
        Objects {
            chosen: Vec::new(),
            drag: None,
            preview: None,
            parts: Parts::default(),
            trial: None,
            panes: Rc::default(),
            bars: Rc::default(),
            pictures: Rc::default(),
            seen: None,
            fonts: Rc::new(FontBook::new(window.text_system().all_font_names())),
            focus: cx.focus_handle(),
        }
    }

    /// For another sheet: nothing on it is selected.
    pub(super) fn leave(&mut self) {
        self.chosen.clear();
        self.parts.leave();
        self.drag = None;
        self.preview = None;
        self.trial = None;
    }

    pub(super) fn fonts(&self) -> Rc<FontBook> {
        self.fonts.clone()
    }

    /// For another workbook in the window.
    pub(super) fn reset(&mut self) {
        self.leave();
        self.pictures = Rc::default();
        self.seen = None;
    }
}

fn pixels(emu: i64) -> f64 {
    emu as f64 / EMU_PER_PIXEL as f64
}

fn emu(pixels: f64) -> i64 {
    (pixels * EMU_PER_PIXEL as f64).round() as i64
}

/// An object's frame on the sheet, in pixels.
pub(super) fn frame_box(frame: &Frame) -> FrameBox {
    FrameBox {
        x: pixels(frame.x),
        y: pixels(frame.y),
        width: pixels(frame.width),
        height: pixels(frame.height),
        rotation: frame.rotation,
        flip_h: frame.flip_h,
        flip_v: frame.flip_v,
    }
}

fn sheet_frame(frame: &FrameBox) -> Frame {
    Frame {
        x: emu(frame.x),
        y: emu(frame.y),
        width: emu(frame.width).max(0),
        height: emu(frame.height).max(0),
        rotation: frame.rotation,
        flip_h: frame.flip_h,
        flip_v: frame.flip_v,
    }
}

fn item(sheet: &Sheet, object: &Object) -> Item {
    Item {
        key: object.id.0,
        frame: frame_box(&sheet.object_frame(object)),
        kind: match &object.kind {
            ObjectKind::Chart(_) => Kind::Upright,
            ObjectKind::Shape(shape) if shape.geometry.is_line() => Kind::Line,
            _ => Kind::Box,
        },
    }
}

/// Puts an object where `frame` says.
fn put(sheet: &Sheet, object: &mut Object, frame: &Frame) {
    object.anchor = sheet.anchor_at(&object.anchor, frame);
    if object.chart().is_none() {
        object.rotation = frame.rotation;
        object.flip_h = frame.flip_h;
        object.flip_v = frame.flip_v;
    }
}

impl WorkbookWindow {
    // ----- What is selected ------------------------------------------------

    fn sheet_items(&self, cx: &App) -> Vec<Item> {
        let sheet = self.sheet_grid(cx).current_sheet();
        let objects = sheet.objects();
        let shown = objects.into_iter().filter(|object| !object.hidden);
        shown.map(|object| item(sheet, object)).collect()
    }

    /// The objects selected on the sheet shown.
    pub(super) fn chosen_objects(&self, cx: &App) -> Vec<ObjectId> {
        let sheet = self.sheet_grid(cx).current_sheet();
        let chosen = self.objects.chosen.iter().copied();
        let there = |id: &ObjectId| sheet.object(*id).is_some_and(|object| !object.hidden);
        chosen.filter(there).collect()
    }

    /// Selects objects, or none, and gives the keys to what is selected.
    pub(super) fn choose_objects(
        &mut self,
        objects: Vec<ObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.objects.chosen != objects {
            self.objects.parts.leave();
        }
        self.objects.chosen = objects;
        self.focus_sheet(window, cx);
        cx.notify();
    }

    /// Gives the keys to the objects selected, or to the cells.
    pub(super) fn focus_sheet(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.sheet_focus(cx), cx);
    }

    /// What has the keys of the sheet: the objects selected, or the cells.
    pub(super) fn sheet_focus(&self, cx: &App) -> FocusHandle {
        match self.chosen_objects(cx).is_empty() {
            true => self.grid.focus_handle(cx),
            false => self.objects.focus.clone(),
        }
    }

    /// The items of the objects selected.
    fn chosen_items(&self, cx: &App) -> Vec<Item> {
        let chosen = self.chosen_objects(cx);
        let mut items = self.sheet_items(cx);
        items.retain(|item| chosen.contains(&ObjectId(item.key)));
        items
    }

    pub(super) fn edit_objects<T>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Option<T> {
        let done = self.grid.update(cx, |grid, cx| {
            cx.notify();
            grid.delegate_mut().edit(edit)
        });
        match done {
            Ok(done) => Some(done),
            Err(error) => {
                self.notify(Toast::error(error.to_string()), window, cx);
                None
            }
        }
    }

    // ----- The keys --------------------------------------------------------

    fn clear_objects(&mut self, _: &ClearObjects, window: &mut Window, cx: &mut Context<Self>) {
        // A drag goes back first, with the objects still selected, and then
        // what is picked in a chart.
        if self.drop_part(cx) {
            return;
        }
        if self.objects.drag.take().is_some() {
            self.objects.preview = None;
            cx.notify();
            return;
        }
        if !self.leave_part(window, cx) {
            self.choose_objects(Vec::new(), window, cx);
        }
    }

    fn select_all_objects(
        &mut self,
        _: &SelectAllObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.sheet_items(cx);
        let all = items.iter().map(|item| ObjectId(item.key)).collect();
        self.choose_objects(all, window, cx);
    }

    fn next_object(&mut self, _: &NextObject, window: &mut Window, cx: &mut Context<Self>) {
        self.step_object(1, window, cx);
    }

    fn previous_object(&mut self, _: &PreviousObject, window: &mut Window, cx: &mut Context<Self>) {
        self.step_object(-1, window, cx);
    }

    /// Selects the object after the one selected, or before it, round to the
    /// other end.
    fn step_object(&mut self, way: isize, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<ObjectId> = self
            .sheet_items(cx)
            .iter()
            .map(|item| ObjectId(item.key))
            .collect();
        let chosen = self.chosen_objects(cx);
        let at = |id: Option<&ObjectId>| ids.iter().position(|other| Some(other) == id);
        let from = if way > 0 {
            chosen.last()
        } else {
            chosen.first()
        };
        let Some(from) = at(from) else {
            return;
        };
        let next = (from as isize + way).rem_euclid(ids.len() as isize) as usize;
        self.choose_objects(vec![ids[next]], window, cx);
    }

    fn nudge(&mut self, (dx, dy): (f64, f64), window: &mut Window, cx: &mut Context<Self>) {
        let little = dx.abs().max(dy.abs()) < NUDGE;
        let step = match (dx, dy) {
            (0.0, up) if up < 0.0 => Step::Up,
            (0.0, _) => Step::Down,
            (left, _) if left < 0.0 => Step::Left,
            _ => Step::Right,
        };
        // With a part of a chart picked the keys are its.
        if (little && self.nudge_part((dx, dy), window, cx))
            || (!little && self.step_part(step, window, cx))
        {
            return;
        }
        let items = self.chosen_items(cx);
        let bounds = items.iter().map(|item| item.frame.bounds());
        let (left, top) = bounds.fold((f64::MAX, f64::MAX), |(left, top), bounds| {
            (left.min(bounds.x), top.min(bounds.y))
        });
        let by = Pt::new(dx.max(-left.max(0.0)), dy.max(-top.max(0.0)));
        if by == Pt::default() {
            return;
        }
        let frames: Vec<(u64, FrameBox)> = items
            .iter()
            .map(|item| (item.key, item.frame.moved(by)))
            .collect();
        self.set_frames(&frames, window, cx);
    }

    fn delete_objects(&mut self, _: &DeleteObjects, window: &mut Window, cx: &mut Context<Self>) {
        if self.delete_part(window, cx) {
            return;
        }
        let chosen = self.chosen_objects(cx);
        if chosen.is_empty() {
            return;
        }
        self.edit_objects(window, cx, |tx| {
            chosen.iter().try_for_each(|id| tx.remove_object(*id))
        });
        self.choose_objects(Vec::new(), window, cx);
    }

    /// Moves the objects selected to the front or the back, keeping their
    /// order among themselves.
    pub(super) fn arrange_objects(
        &mut self,
        to: Arrange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut chosen: Vec<ObjectId> = self
            .chosen_items(cx)
            .iter()
            .map(|item| ObjectId(item.key))
            .collect();
        if matches!(to, Arrange::Forward | Arrange::ToBack) {
            chosen.reverse();
        }
        self.edit_objects(window, cx, |tx| {
            chosen.iter().try_for_each(|id| tx.arrange_object(*id, to))
        });
    }
}
