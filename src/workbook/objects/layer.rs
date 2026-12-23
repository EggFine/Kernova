//! The layer over the grid that draws a sheet's objects, and the corners
//! of cells.

use super::super::WorkbookWindow;
use super::super::grid::SheetGrid;
use super::super::marks::paint_corners;
use super::pane::{Pane, ScrollBars, panes_of};
use super::{
    CopyObjects, CutObjects, NUDGE, NudgeDown, NudgeDownLittle, NudgeLeft, NudgeLeftLittle,
    NudgeRight, NudgeRightLittle, NudgeUp, NudgeUpLittle, OBJECTS, PasteObjects, Trial, frame_box,
    sheet_frame,
};
use crate::frame_edit::{self, FrameBox, Item, Look, Pt};
use gpui_kit::*;
use kernova_editor::fonts::FontBook;
use kernova_editor::sheet_view::{SheetObjects, SheetPictures};
use kernova_sheet::{Frame, ObjectId};
use neo_ui::grid::{CopyCells, CutCells, DataGrid, PasteCells};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

impl WorkbookWindow {
    /// The objects over the cells, drawn by a layer of the size of the grid
    /// under it.
    pub(in crate::workbook) fn object_layer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let version = self.sheet_grid(cx).changes();
        if self.objects.seen != Some(version) {
            self.objects.seen = Some(version);
            let mut pictures = (*self.objects.pictures).clone();
            pictures.update(&self.sheet_grid(cx).workbook);
            self.objects.pictures = Rc::new(pictures);
        }
        let chosen = self.chosen_objects(cx);
        let moved: HashMap<u64, FrameBox> = self
            .objects
            .preview
            .iter()
            .flat_map(|preview| preview.frames.iter().copied())
            .collect();
        let dragging = self.objects.drag.as_ref().is_some_and(|drag| drag.started);
        // With Ctrl the objects stay, and copies of them move.
        let copying = self.objects.drag.as_ref().is_some_and(|drag| {
            drag.started && drag.moves && drag.last.1.secondary(cx) && !moved.is_empty()
        });
        let mut shown: Vec<(Item, Frame)> = Vec::new();
        for item in self.sheet_items(cx) {
            let place = |item: Item| (item, sheet_frame(&item.frame));
            match moved.get(&item.key) {
                Some(frame) => {
                    if copying {
                        shown.push(place(item));
                    }
                    shown.push(place(Item {
                        frame: *frame,
                        ..item
                    }));
                }
                None => shown.push(place(item)),
            }
        }
        let framed: Vec<Item> = shown
            .iter()
            .map(|(item, _)| *item)
            .filter(|item| chosen.contains(&ObjectId(item.key)))
            .filter(|item| moved.get(&item.key).is_none_or(|at| *at == item.frame))
            .collect();
        let look = Look {
            // The sheet is paper in either look, so the frames keep Office's
            // greys on it.
            accent: gpui_kit::hsla(0.0, 0.0, 0.36, 1.0),
            handle: gpui_kit::white(),
            guide: gpui_kit::hsla(0.0, 0.8, 0.55, 1.0),
            marquee: gpui_kit::hsla(0.0, 0.0, 0.5, 0.14),
        };
        let trial = self.objects.trial.clone();
        let layer = Layer {
            book: cx.entity(),
            grid: self.grid.clone(),
            panes: self.objects.panes.clone(),
            bars: self.objects.bars.clone(),
            pictures: self.objects.pictures.clone(),
            fonts: self.objects.fonts.clone(),
            version,
            shown,
            trial,
            framed,
            handles: !dragging,
            dragging: self.objects.drag.is_some(),
            look,
        };
        let layer = Rc::new(layer);
        let laid = layer.clone();
        let keys = div()
            .id("sheet-objects")
            .key_context(OBJECTS)
            .track_focus(&self.objects.focus)
            .on_action(cx.listener(Self::clear_objects))
            .on_action(cx.listener(Self::select_all_objects))
            .on_action(cx.listener(Self::next_object))
            .on_action(cx.listener(Self::previous_object))
            .on_action(cx.listener(Self::delete_objects))
            .on_action(cx.listener(Self::cut_objects))
            .on_action(cx.listener(Self::copy_objects))
            .on_action(cx.listener(Self::paste_objects))
            .on_action(cx.listener(Self::duplicate_objects))
            // The ribbon's, which it sends to whatever has the keys.
            .on_action(cx.listener(|this, _: &CutCells, window, cx| {
                this.cut_objects(&CutObjects, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CopyCells, window, cx| {
                this.copy_objects(&CopyObjects, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PasteCells, window, cx| {
                this.paste_objects(&PasteObjects, window, cx)
            }));
        let keys = nudges(keys, cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(keys)
            // Also with no object on the sheet: a new one goes by where the
            // panes are.
            .child(
                canvas(
                    move |area, window, cx| laid.prepaint(area, window, cx),
                    move |_, laid, window, cx| layer.paint(laid, window, cx),
                )
                .size_full(),
            )
            .into_any_element()
    }
}

/// The arrow keys, on what has the keys of the objects selected.
fn nudges(keys: Stateful<Div>, cx: &mut Context<WorkbookWindow>) -> Stateful<Div> {
    macro_rules! on {
        ($keys:expr, $($action:ident => $by:expr),*) => {
            $keys$(.on_action(cx.listener(|this, _: &$action, window, cx| {
                this.nudge($by, window, cx)
            })))*
        };
    }
    on!(keys,
        NudgeLeft => (-NUDGE, 0.0),
        NudgeRight => (NUDGE, 0.0),
        NudgeUp => (0.0, -NUDGE),
        NudgeDown => (0.0, NUDGE),
        NudgeLeftLittle => (-1.0, 0.0),
        NudgeRightLittle => (1.0, 0.0),
        NudgeUpLittle => (0.0, -1.0),
        NudgeDownLittle => (0.0, 1.0)
    )
}

/// What the layer over the grid draws in one frame.
struct Layer {
    book: Entity<WorkbookWindow>,
    grid: Entity<DataGrid<SheetGrid>>,
    panes: Rc<RefCell<Vec<Pane>>>,
    bars: Rc<RefCell<ScrollBars>>,
    pictures: Rc<SheetPictures>,
    fonts: Rc<FontBook>,
    version: u64,
    /// The objects from back to front, where they are or a drag has them.
    shown: Vec<(Item, Frame)>,
    trial: Option<Trial>,
    /// Those with a frame around them.
    framed: Vec<Item>,
    handles: bool,
    dragging: bool,
    look: Look,
}

/// Where the layer was laid out: the panes, with the selected objects'
/// handles in each, and what of the grid the objects take the pointer from.
struct Laid {
    panes: Vec<(Pane, Vec<(Hitbox, CursorStyle)>)>,
    area: Hitbox,
}

impl Layer {
    fn prepaint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Laid {
        // The grid under the layer has been laid out by now, and knows where
        // it is scrolled to.
        let mut panes = panes_of(self.grid.read(cx), area, window.scale_factor());
        let bars = self.bars.clone();
        bars.borrow_mut().make_room(&mut panes, area, window, cx);
        *self.panes.borrow_mut() = panes.clone();
        let hitbox = window.insert_hitbox(area, HitboxBehavior::Normal);
        let handles = |pane: &Pane, window: &mut Window| {
            if !self.handles {
                return Vec::new();
            }
            let items: Vec<Item> = self.framed.iter().map(|item| pane.local(item)).collect();
            window.with_content_mask(Some(ContentMask { bounds: pane.clip }), |window| {
                frame_edit::handle_hitboxes(&items, &pane.view, window)
            })
        };
        Laid {
            panes: panes
                .into_iter()
                .map(|pane| (pane, handles(&pane, window)))
                .collect(),
            area: hitbox,
        }
    }

    fn paint(&self, laid: Laid, window: &mut Window, cx: &mut App) {
        for (pane, handles) in &laid.panes {
            window.with_content_mask(Some(ContentMask { bounds: pane.clip }), |window| {
                paint_corners(pane, &self.grid, window, cx);
                self.paint_pane(pane, handles, window, cx)
            });
        }
        if self.shown.is_empty() {
            return;
        }
        let (book, area) = (self.book.clone(), laid.area);
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            // Not under a menu open over the sheet. The layer is over the
            // grid, so it hears of a press first.
            if phase != DispatchPhase::Bubble || !area.is_hovered(window) {
                return;
            }
            if book.update(cx, |this, cx| this.object_down(event, window, cx)) {
                cx.stop_propagation();
            }
        });
        if !self.dragging {
            return;
        }
        let book = self.book.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                book.update(cx, |this, cx| this.object_move(event, window, cx));
            }
        });
        let book = self.book.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                book.update(cx, |this, cx| {
                    if let Some(drag) = &mut this.objects.drag {
                        drag.last = (event.position, event.modifiers);
                    }
                    this.object_up(window, cx)
                });
            }
        });
    }

    fn paint_pane(
        &self,
        pane: &Pane,
        handles: &[(Hitbox, CursorStyle)],
        window: &mut Window,
        cx: &mut App,
    ) {
        for (item, frame) in &self.shown {
            if !pane.shows(item) {
                continue;
            }
            if let Some(trial) = &self.trial
                && trial.instead == Some(ObjectId(item.key))
            {
                trial.paint(&item.frame, pane, &self.fonts, window, cx);
                continue;
            }
            let local = pane.local(item).frame;
            let origin = pane.view.screen(Pt::new(local.x, local.y));
            self.grid.update(cx, |grid, cx| {
                let objects = SheetObjects {
                    workbook: &grid.delegate().workbook,
                    state: self.version,
                    pictures: &self.pictures,
                    fonts: &self.fonts,
                };
                let zoom = pane.view.scale;
                objects.paint(ObjectId(item.key), frame, origin, zoom, window, cx);
            });
        }
        if let Some(trial) = &self.trial
            && trial.instead.is_none()
        {
            trial.paint(&frame_box(&trial.frame), pane, &self.fonts, window, cx);
        }
        let framed: Vec<Item> = self.framed.iter().map(|item| pane.local(item)).collect();
        frame_edit::paint_selection(
            &framed,
            self.handles,
            handles,
            &pane.view,
            &self.look,
            window,
        );
    }
}
