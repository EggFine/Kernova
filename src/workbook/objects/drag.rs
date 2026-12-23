//! The pointer over a sheet's objects: it selects them, drags them, pulls
//! their handles, and opens their menu.

use super::super::WorkbookWindow;
use super::pane::Pane;
use super::{CopyObjects, CutObjects, DeleteObjects, PasteObjects};
use super::{emu, on_clipboard, pixels, put, sheet_frame};
use crate::frame_edit::{self, FrameBox, Gesture, Hit, Item, Mods, Preview, Pt, Rect};
use gpui_kit::*;
use kernova_sheet::{Arrange, ObjectId, Sheet};
use neo_ui::grid::{GridCell, GridHit};
use neo_ui::{MenuItem, PointMenu};

/// How far the pointer goes before a press becomes a drag.
const DRAG_FROM: f32 = 3.0;
/// A press on an object, and the drag it may become.
pub(super) struct ObjectDrag {
    gesture: Gesture,
    from: Point<Pixels>,
    /// Where the pointer was last, with the keys held then.
    pub(super) last: (Point<Pixels>, Modifiers),
    /// Whether the pointer has gone far enough to be a drag.
    pub(super) started: bool,
    /// Whether it moves the objects, rather than resizes or turns them.
    pub(super) moves: bool,
    /// What is selected if the press turns out a click and no drag: an
    /// object pressed that was selected already is so alone, or with Shift
    /// or Ctrl no more.
    clicked: Option<Vec<ObjectId>>,
    /// The sheet is scrolling to follow the pointer.
    scrolling: bool,
}

fn mods(modifiers: &Modifiers, cx: &App) -> Mods {
    Mods {
        shift: modifiers.shift,
        ctrl: modifiers.secondary(cx),
        alt: modifiers.alt,
    }
}

/// The edge of the cell at a point of the sheet that is nearest it.
fn cell_edge(sheet: &Sheet, at: Pt) -> Pt {
    let place = sheet.corner_at(emu(at.x), emu(at.y));
    let (row, col) = (place.cell.row, place.cell.col);
    let (width, height) = (
        kernova_sheet::column_pixels(sheet.column_width(col)) as f64,
        kernova_sheet::row_pixels(sheet.row_height(row)) as f64,
    );
    let (x, y) = (pixels(place.x), pixels(place.y));
    let onto = |into: f64, size: f64| match into * 2.0 >= size {
        true => size - into,
        false => -into,
    };
    Pt::new(at.x + onto(x, width), at.y + onto(y, height))
}

impl WorkbookWindow {
    /// The pane a point is in, or the nearest to it.
    fn pane_at(&self, at: Point<Pixels>) -> Option<Pane> {
        let panes = self.objects.panes.borrow();
        let away = |pane: &&Pane| {
            let clip = pane.clip;
            let beyond = |at: Pixels, from: Pixels, to: Pixels| {
                f32::from((from - at).max(at - to).max(px(0.0)))
            };
            beyond(at.x, clip.left(), clip.right()) + beyond(at.y, clip.top(), clip.bottom())
        };
        let mut nearest = panes.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        nearest.take().copied()
    }

    /// The pane that is pressed, and what of the objects there is.
    pub(super) fn pressed(&self, at: Point<Pixels>, cx: &App) -> Option<(Pane, Hit)> {
        let pane = self.pane_at(at).filter(|pane| pane.clip.contains(&at))?;
        let items: Vec<Item> = self
            .sheet_items(cx)
            .iter()
            .map(|item| pane.local(item))
            .collect();
        let chosen: Vec<u64> = self.chosen_objects(cx).iter().map(|id| id.0).collect();
        Some((pane, frame_edit::hit(&items, &chosen, at, &pane.view)))
    }

    /// A press over the sheet: whether an object takes it, rather than the
    /// cells.
    pub(super) fn object_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.end_typing(true, window, cx);
        let Some((pane, hit)) = self.pressed(event.position, cx) else {
            return false;
        };
        let (key, handle) = match hit {
            Hit::Handle(key, handle) => (key, Some(handle)),
            Hit::Item(key) => (key, None),
            Hit::Empty => {
                // The cell under the pointer takes the press, and the keys.
                if !self.objects.chosen.is_empty() {
                    self.objects.chosen.clear();
                    self.objects.parts.leave();
                    cx.notify();
                }
                return false;
            }
        };
        self.commit_typing(window, cx);
        let id = ObjectId(key);
        let mut chosen = self.chosen_objects(cx);
        let was_chosen = chosen.contains(&id);
        match event.button {
            MouseButton::Left => {}
            MouseButton::Right => {
                if !was_chosen {
                    self.choose_objects(vec![id], window, cx);
                }
                if handle.is_none() {
                    self.pick_part_at(event.position, &pane, window, cx);
                }
                self.focus_sheet(window, cx);
                let position = event.position;
                cx.defer_in(window, move |this, window, cx| {
                    this.open_object_menu(position, window, cx)
                });
                return true;
            }
            _ => return true,
        }
        let held = mods(&event.modifiers, cx);
        // Inside the only chart selected a press picks a part of it.
        let alone = chosen == [id] && !held.shift && !held.ctrl;
        if alone && handle.is_none() && self.part_down(event, &pane, window, cx) {
            self.focus_sheet(window, cx);
            return true;
        }
        let at = pane.on_sheet(event.position);
        let mut clicked = None;
        let gesture = match handle {
            Some(handle) => Gesture::resizing(at, key, handle, self.chosen_items(cx)),
            None => {
                match (was_chosen, held.shift || held.ctrl) {
                    (true, false) => clicked = Some(vec![id]),
                    (true, true) => {
                        let others = chosen.iter().copied().filter(|other| *other != id);
                        clicked = Some(others.collect());
                    }
                    (false, true) => chosen.push(id),
                    (false, false) => chosen = vec![id],
                }
                self.choose_objects(chosen, window, cx);
                Gesture::moving(at, self.chosen_items(cx), &[], Rect::default())
            }
        };
        self.focus_sheet(window, cx);
        self.objects.preview = None;
        self.objects.drag = Some(ObjectDrag {
            gesture,
            from: event.position,
            last: (event.position, event.modifiers),
            started: false,
            moves: handle.is_none(),
            clicked,
            scrolling: false,
        });
        cx.notify();
        true
    }

    /// What the drag shows with the pointer where it is.
    fn drag_preview(&self, cx: &App) -> Option<Preview> {
        let drag = self.objects.drag.as_ref()?;
        let (position, modifiers) = drag.last;
        let pane = self.pane_at(position)?;
        let sheet = self.sheet_grid(cx).current_sheet();
        let held = mods(&modifiers, cx);
        // Excel's objects line up with the cells, and only with Alt.
        let onto_cells = held.alt;
        let held = Mods {
            alt: true,
            ctrl: held.ctrl && !drag.moves,
            ..held
        };
        let mut at = pane.on_sheet(position);
        if onto_cells && !drag.moves {
            at = cell_edge(sheet, at);
        }
        let mut preview = drag.gesture.update(at, held, &pane.view);
        if drag.moves {
            let bounds = preview.frames.iter().map(|(_, frame)| frame.bounds());
            let Some(corner) = bounds.fold(None, |corner: Option<Pt>, bounds| {
                Some(corner.map_or(Pt::new(bounds.x, bounds.y), |corner| {
                    Pt::new(corner.x.min(bounds.x), corner.y.min(bounds.y))
                }))
            }) else {
                return Some(preview);
            };
            // Nothing goes past the sheet's top or left.
            let inside = Pt::new(corner.x.max(0.0), corner.y.max(0.0));
            let to = match onto_cells {
                true => cell_edge(sheet, inside),
                false => inside,
            };
            let by = Pt::new(to.x - corner.x, to.y - corner.y);
            for (_, frame) in &mut preview.frames {
                *frame = frame.moved(by);
            }
        }
        Some(preview)
    }

    pub(super) fn object_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.objects.parts.drag.is_some() {
            self.part_move(event, window, cx);
            return;
        }
        let Some(drag) = &mut self.objects.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // Let go outside the window.
            self.object_up(window, cx);
            return;
        }
        drag.last = (event.position, event.modifiers);
        if !drag.started {
            let gone = event.position - drag.from;
            if f32::from(gone.x).hypot(f32::from(gone.y)) < DRAG_FROM {
                return;
            }
            drag.started = true;
        }
        self.objects.preview = self.drag_preview(cx);
        self.follow_pointer(window, cx);
        cx.notify();
    }

    /// Scrolls the sheet while the pointer drags past its edge.
    fn follow_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let drag = self.objects.drag.as_ref();
        let Some(drag) = drag.filter(|drag| drag.started && !drag.scrolling) else {
            return;
        };
        let at = drag.last.0;
        let Some(free) = self.objects.panes.borrow().last().copied() else {
            return;
        };
        let clip = free.clip;
        let past = |at: Pixels, from: Pixels, to: Pixels| i64::from(at > to) - i64::from(at < from);
        let (across, down) = (
            past(at.x, clip.left(), clip.right()),
            past(at.y, clip.top(), clip.bottom()),
        );
        // Over the frozen rows and columns an object can be let go of.
        let over_frozen = self
            .pane_at(at)
            .is_some_and(|pane| pane.clip != clip && pane.clip.contains(&at));
        if (across, down) == (0, 0) || over_frozen {
            return;
        }
        if let Some(drag) = &mut self.objects.drag {
            drag.scrolling = true;
        }
        let grid = self.grid.clone();
        let near = |at: Pixels, from: Pixels, to: Pixels, way: i64| match way {
            1 => to - px(2.0),
            -1 => from + px(2.0),
            _ => at,
        };
        let edge = point(
            near(at.x, clip.left(), clip.right(), across),
            near(at.y, clip.top(), clip.bottom(), down),
        );
        grid.update(cx, |grid, cx| {
            if let Some(GridHit::Cell(cell)) = grid.hit_test(edge) {
                let on = |at: u32, way: i64, count: u32| {
                    (i64::from(at) + way).clamp(0, i64::from(count) - 1) as u32
                };
                let next = GridCell::new(
                    on(cell.row, down, grid.rows().count()),
                    on(cell.col, across, grid.columns().count()),
                );
                grid.scroll_to(next, cx);
            }
        });
        cx.on_next_frame(window, |this, window, cx| {
            if let Some(drag) = &mut this.objects.drag {
                drag.scrolling = false;
                this.objects.preview = this.drag_preview(cx);
                this.follow_pointer(window, cx);
                cx.notify();
            }
        });
    }

    pub(super) fn object_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.objects.parts.drag.is_some() {
            self.part_up(window, cx);
            return;
        }
        let last = self.drag_preview(cx);
        let Some(drag) = self.objects.drag.take() else {
            return;
        };
        self.objects.preview = None;
        cx.notify();
        if !drag.started {
            if let Some(chosen) = drag.clicked {
                self.choose_objects(chosen, window, cx);
            }
            return;
        }
        let frames = last.map(|preview| preview.frames).unwrap_or_default();
        if drag.moves && drag.last.1.secondary(cx) {
            self.add_copies_at(&frames, window, cx);
        } else {
            self.set_frames(&frames, window, cx);
        }
    }

    /// Puts objects in new frames, as one step.
    pub(super) fn set_frames(
        &mut self,
        frames: &[(u64, FrameBox)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if frames.is_empty() {
            return;
        }
        let sheet = self.sheet_grid(cx).current_sheet().clone();
        self.edit_objects(window, cx, |tx| {
            for (key, frame) in frames {
                tx.update_object(ObjectId(*key), |object| {
                    put(&sheet, object, &sheet_frame(frame));
                    Ok(())
                })?;
            }
            Ok(())
        });
    }

    fn open_object_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let book = cx.entity().downgrade();
        let can_paste = on_clipboard(cx);
        let command =
            move |label: &'static str, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let book = book.clone();
                MenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = book.update(cx, |this, cx| run(this, window, cx));
                })
            };
        let builder = move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
            menu.item(command("剪切 (Ctrl+X)", |this, window, cx| {
                this.cut_objects(&CutObjects, window, cx)
            }))
            .item(command("复制 (Ctrl+C)", |this, window, cx| {
                this.copy_objects(&CopyObjects, window, cx)
            }))
            .item(
                command("粘贴 (Ctrl+V)", |this, window, cx| {
                    this.paste_objects(&PasteObjects, window, cx)
                })
                .disabled(!can_paste),
            )
            .item(command("删除 (Delete)", |this, window, cx| {
                this.delete_objects(&DeleteObjects, window, cx)
            }))
            .separator()
            .item(command("置于顶层", |this, window, cx| {
                this.arrange_objects(Arrange::ToFront, window, cx)
            }))
            .item(command("上移一层", |this, window, cx| {
                this.arrange_objects(Arrange::Forward, window, cx)
            }))
            .item(command("下移一层", |this, window, cx| {
                this.arrange_objects(Arrange::Backward, window, cx)
            }))
            .item(command("置于底层", |this, window, cx| {
                this.arrange_objects(Arrange::ToBack, window, cx)
            }))
        };
        self.context_menu = Some(PointMenu::open(
            at,
            window,
            cx,
            builder,
            |this: &mut Self, window, cx| {
                this.context_menu = None;
                this.focus_sheet(window, cx);
                cx.notify();
            },
        ));
        cx.notify();
    }
}
