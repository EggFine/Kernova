//! The shapes on the slide shown, as PowerPoint handles them: a click
//! selects one, Shift or Ctrl adds or takes one away, a drag on the empty
//! slide draws a marquee, Tab goes through them in their order and Esc lets
//! go. Selected shapes move by a drag or the arrow keys (Ctrl for a point
//! at a time), snapping to the other shapes and the slide unless Alt is
//! held; their handles resize them (Shift keeps the proportions, Ctrl keeps
//! the centre), the round handle turns them (Shift by 15°), and a line's
//! ends move alone. Delete removes them; Ctrl+X, Ctrl+C, Ctrl+V and Ctrl+D
//! cut, copy, paste and duplicate them; 排列 orders, aligns, distributes,
//! turns and flips them. Each is one step to undo.
//!
//! The frames, handles and guides are [`crate::frame_edit`]'s, which knows
//! nothing of slides; this is what ties them to the presentation.

use super::text_edit::{TextMarks, clicks_into_text, has_text};
use super::{CopySlides, CutSlides, PasteSlides, PresentationWindow, SLIDE_CONTEXT};
use crate::frame_edit::{
    self, FrameBox, Gesture, Hit, Item, Kind, Look, Mods, Preview, Pt, Rect, View,
};
use gpui_kit::*;
use kernova_editor::slide_view::{slide_points, table_heights};
use kernova_slides::{
    Frame, ImageData, ImageId, Origin, Shape, ShapeId, ShapeKind, Slide, SlideId, ZOrder,
};
use neo_ui::{MenuItem, PointMenu};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

actions!(
    kernova_presentation,
    [
        SelectAllObjects,
        ClearObjects,
        NextObject,
        PreviousObject,
        DeleteObjects,
        CutObjects,
        CopyObjects,
        PasteObjects,
        DuplicateObjects,
        BringToFront,
        SendToBack,
        BringForward,
        SendBackward,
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

/// The slide shown while shapes on it are selected.
const OBJECTS: &str = "SlideView && Objects";

/// EMU to the point.
const EMU_PER_PT: f64 = 12_700.0;
/// How far the arrow keys move shapes: a twelfth of an inch, PowerPoint's
/// grid, or with Ctrl a point.
const NUDGE: f64 = 6.0;
const NUDGE_LITTLE: f64 = 1.0;
/// How far a copy pasted onto the slide it came from, or duplicated, is
/// put from the shape, so that it does not hide behind it.
const COPY_OFFSET: f64 = 18.0;
/// How far the pointer goes before a press becomes a drag.
const DRAG_FROM: f32 = 3.0;

pub(super) fn bind_keys(cx: &mut App, key: impl Fn(&'static str, &'static str) -> &'static str) {
    cx.bind_keys([
        KeyBinding::new(
            key("cmd-a", "ctrl-a"),
            SelectAllObjects,
            Some(SLIDE_CONTEXT),
        ),
        KeyBinding::new("tab", NextObject, Some(SLIDE_CONTEXT)),
        KeyBinding::new("shift-tab", PreviousObject, Some(SLIDE_CONTEXT)),
        KeyBinding::new(key("cmd-v", "ctrl-v"), PasteObjects, Some(SLIDE_CONTEXT)),
        // With shapes selected, these act on them; bound after the slide's
        // own, so that they come first.
        KeyBinding::new("escape", ClearObjects, Some(OBJECTS)),
        KeyBinding::new("delete", DeleteObjects, Some(OBJECTS)),
        KeyBinding::new("backspace", DeleteObjects, Some(OBJECTS)),
        KeyBinding::new(key("cmd-x", "ctrl-x"), CutObjects, Some(OBJECTS)),
        KeyBinding::new(key("cmd-c", "ctrl-c"), CopyObjects, Some(OBJECTS)),
        KeyBinding::new(key("cmd-d", "ctrl-d"), DuplicateObjects, Some(OBJECTS)),
        KeyBinding::new(
            key("cmd-shift-]", "ctrl-shift-]"),
            BringToFront,
            Some(OBJECTS),
        ),
        KeyBinding::new(
            key("cmd-shift-[", "ctrl-shift-["),
            SendToBack,
            Some(OBJECTS),
        ),
        KeyBinding::new(key("cmd-]", "ctrl-]"), BringForward, Some(OBJECTS)),
        KeyBinding::new(key("cmd-[", "ctrl-["), SendBackward, Some(OBJECTS)),
        KeyBinding::new("left", NudgeLeft, Some(OBJECTS)),
        KeyBinding::new("right", NudgeRight, Some(OBJECTS)),
        KeyBinding::new("up", NudgeUp, Some(OBJECTS)),
        KeyBinding::new("down", NudgeDown, Some(OBJECTS)),
        KeyBinding::new(key("cmd-left", "ctrl-left"), NudgeLeftLittle, Some(OBJECTS)),
        KeyBinding::new(
            key("cmd-right", "ctrl-right"),
            NudgeRightLittle,
            Some(OBJECTS),
        ),
        KeyBinding::new(key("cmd-up", "ctrl-up"), NudgeUpLittle, Some(OBJECTS)),
        KeyBinding::new(key("cmd-down", "ctrl-down"), NudgeDownLittle, Some(OBJECTS)),
    ]);
}

/// A press on the slide, and the drag it may become.
pub(super) struct ObjectDrag {
    gesture: Gesture,
    from: Point<Pixels>,
    /// Whether the pointer has gone far enough to be a drag.
    started: bool,
    /// A shape pressed that was already selected: a click on it, without
    /// a drag, selects it alone, as in PowerPoint.
    clicked: Option<ShapeId>,
    /// A marquee with Shift or Ctrl adds to the selection.
    extend: bool,
    /// A placeholder or text box pressed, and where on the slide: a click
    /// on it, without a drag, puts the caret there.
    text_at: Option<(ShapeId, (f32, f32))>,
}

/// Which shapes are selected, on which slide, and the drag under way.
#[derive(Default)]
pub(super) struct Objects {
    slide: Option<SlideId>,
    shapes: Vec<ShapeId>,
    drag: Option<ObjectDrag>,
    preview: Option<Preview>,
    /// Where the slide was last drawn.
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    /// A file was opened whose tables may say they are another size than
    /// their columns and rows make them.
    pub(super) tables_unfitted: bool,
}

impl Objects {
    /// The guides the drag under way shows.
    #[cfg(test)]
    pub(super) fn preview_guides(&self) -> Vec<frame_edit::Guide> {
        self.preview
            .as_ref()
            .map(|preview| preview.guides.clone())
            .unwrap_or_default()
    }
}

/// What the slide area draws over the slide: the selected shapes' frames,
/// with a drag's new frames, its guides and its marquee.
pub(super) struct ObjectsOverlay {
    pub(super) items: Vec<Item>,
    pub(super) handles: bool,
    pub(super) guides: Vec<frame_edit::Guide>,
    pub(super) marquee: Option<Rect>,
    pub(super) look: Look,
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) width: f32,
    pub(super) dragging: bool,
    /// The text selected and the caret, in the shape being edited.
    pub(super) marks: TextMarks,
    /// Whether a drag is selecting text.
    pub(super) selecting: bool,
}

impl ObjectsOverlay {
    /// The handles' places for the pointer, while the frame is laid out.
    pub(super) fn prepaint(&self, window: &mut Window) -> Vec<(Hitbox, CursorStyle)> {
        match view_of(self.bounds.get(), self.width) {
            Some(view) if self.handles => frame_edit::handle_hitboxes(&self.items, &view, window),
            _ => Vec::new(),
        }
    }

    pub(super) fn paint(&self, hitboxes: &[(Hitbox, CursorStyle)], window: &mut Window) {
        let Some(view) = view_of(self.bounds.get(), self.width) else {
            return;
        };
        frame_edit::paint_selection(
            &self.items,
            self.handles,
            hitboxes,
            &view,
            &self.look,
            window,
        );
        frame_edit::paint_guides(&self.guides, &view, &self.look, window);
        if let Some(area) = self.marquee {
            frame_edit::paint_marquee(area, &view, &self.look, window);
        }
        self.paint_marks(&view, window);
    }

    /// The text selected, an input method's composition underlined, and
    /// the caret.
    fn paint_marks(&self, view: &View, window: &mut Window) {
        let screen = |(x, y): (f32, f32)| view.screen(Pt::new(f64::from(x), f64::from(y)));
        for quad in &self.marks.highlight {
            let mut path = PathBuilder::fill();
            path.move_to(screen(quad[0]));
            for corner in &quad[1..] {
                path.line_to(screen(*corner));
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, gpui_kit::hsla(0.58, 0.75, 0.55, 0.32));
            }
        }
        for quad in &self.marks.composing {
            let mut line = PathBuilder::stroke(px(1.0));
            line.move_to(screen(quad[3]));
            line.line_to(screen(quad[2]));
            if let Ok(path) = line.build() {
                window.paint_path(path, gpui_kit::black());
            }
        }
        if let Some((top, bottom)) = self.marks.caret {
            let mut line = PathBuilder::stroke(px(1.5));
            line.move_to(screen(top));
            line.line_to(screen(bottom));
            if let Ok(path) = line.build() {
                window.paint_path(path, gpui_kit::black());
            }
        }
    }
}

/// Shapes cut or copied, with their pictures, for any presentation window
/// to paste.
pub(super) struct ShapeClipboard {
    shapes: Vec<Shape>,
    images: HashMap<ImageId, ImageData>,
    /// The text put on the system's clipboard with them: while it is still
    /// there, a paste pastes these shapes.
    text: String,
    /// The slide they came from, and how many times they have been pasted
    /// back onto it: each copy there goes a little further off.
    from: Option<SlideId>,
    pasted_back: u32,
}

impl Global for ShapeClipboard {}

/// A menu item that runs `run` on the window.
pub(super) fn command(
    shown: &WeakEntity<PresentationWindow>,
    label: &'static str,
    run: fn(&mut PresentationWindow, &mut Window, &mut Context<PresentationWindow>),
) -> MenuItem {
    let shown = shown.clone();
    MenuItem::new(label).on_click(move |_, window, cx| {
        let _ = shown.update(cx, |this, cx| run(this, window, cx));
    })
}

fn view_of(bounds: Bounds<Pixels>, width: f32) -> Option<View> {
    let shown = f32::from(bounds.size.width);
    (width > 0.0 && shown > 0.0).then(|| View {
        origin: bounds.origin,
        scale: shown / width,
    })
}

fn points(emu: i64) -> f64 {
    emu as f64 / EMU_PER_PT
}

fn emu(points: f64) -> i64 {
    (points * EMU_PER_PT).round() as i64
}

/// A shape's frame on the page of points.
fn frame_box(frame: &Frame) -> FrameBox {
    FrameBox {
        x: points(frame.x),
        y: points(frame.y),
        width: points(frame.width),
        height: points(frame.height),
        rotation: frame.rotation,
        flip_h: frame.flip_h,
        flip_v: frame.flip_v,
    }
}

fn slide_frame(frame: &FrameBox) -> Frame {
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

/// Whether PowerPoint handles a shape by its two ends: its lines and
/// connectors.
fn is_line(shape: &Shape) -> bool {
    matches!(&shape.kind, ShapeKind::Geometry(geometry) if geometry.is_line())
}

fn item(shape: &Shape) -> Item {
    Item {
        key: shape.id.0,
        frame: frame_box(&shape.frame),
        // A table does not turn, as in PowerPoint: no handle to turn it.
        kind: if is_line(shape) {
            Kind::Line
        } else if matches!(shape.kind, ShapeKind::Table(_)) {
            Kind::Upright
        } else {
            Kind::Box
        },
    }
}

fn mods(modifiers: &Modifiers, cx: &App) -> Mods {
    Mods {
        shift: modifiers.shift,
        ctrl: modifiers.secondary(cx),
        alt: modifiers.alt,
    }
}

/// How the selected shapes' bounds go when aligned or distributed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
    Across,
    Down,
}

impl Align {
    pub(super) const ALL: [Align; 8] = [
        Align::Left,
        Align::Centre,
        Align::Right,
        Align::Top,
        Align::Middle,
        Align::Bottom,
        Align::Across,
        Align::Down,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Align::Left => "左对齐",
            Align::Centre => "水平居中",
            Align::Right => "右对齐",
            Align::Top => "顶端对齐",
            Align::Middle => "垂直居中",
            Align::Bottom => "底端对齐",
            Align::Across => "横向分布",
            Align::Down => "纵向分布",
        }
    }
}

/// Turning and mirroring, as 排列 → 旋转 has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    Right,
    Left,
    FlipVertical,
    FlipHorizontal,
}

impl Turn {
    pub(super) const ALL: [Turn; 4] = [
        Turn::Right,
        Turn::Left,
        Turn::FlipVertical,
        Turn::FlipHorizontal,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Turn::Right => "向右旋转 90°",
            Turn::Left => "向左旋转 90°",
            Turn::FlipVertical => "垂直翻转",
            Turn::FlipHorizontal => "水平翻转",
        }
    }
}

impl PresentationWindow {
    pub(super) fn shown_slide(&self) -> Option<&Slide> {
        self.presentation.slides().get(self.current)
    }

    /// The selected shapes on the slide shown, back to front.
    /// A shape on the slide shown.
    pub(super) fn shape_on_slide(&self, id: ShapeId) -> Option<&Shape> {
        self.presentation.slides().get(self.current)?.shape(id)
    }

    pub(super) fn selected_shapes(&self) -> Vec<ShapeId> {
        let Some(slide) = self.shown_slide() else {
            return Vec::new();
        };
        if self.objects.slide != Some(slide.id) {
            return Vec::new();
        }
        slide
            .shapes
            .iter()
            .map(|shape| shape.id)
            .filter(|id| self.objects.shapes.contains(id))
            .collect()
    }

    pub(super) fn any_selected(&self) -> bool {
        !self.selected_shapes().is_empty()
    }

    pub(super) fn select_shapes(&mut self, shapes: Vec<ShapeId>, cx: &mut Context<Self>) {
        self.objects.slide = self.shown_slide().map(|slide| slide.id);
        self.objects.shapes = shapes;
        cx.notify();
    }

    fn items(&self) -> Vec<Item> {
        self.shown_slide()
            .map(|slide| slide.shapes.iter().map(item).collect())
            .unwrap_or_default()
    }

    /// Where the slide is on the screen, and how large.
    pub(super) fn view_of_slide(&self) -> Option<View> {
        self.view()
    }

    fn view(&self) -> Option<View> {
        view_of(
            self.objects.bounds.get(),
            slide_points(&self.presentation).0,
        )
    }

    fn page(&self) -> Rect {
        let (width, height) = slide_points(&self.presentation);
        Rect::new(0.0, 0.0, f64::from(width), f64::from(height))
    }

    /// The frames a drag has the shapes in for now, for drawing the slide.
    pub(super) fn moved_frames(&self) -> Option<HashMap<ShapeId, Frame>> {
        let preview = self.objects.preview.as_ref()?;
        (!preview.frames.is_empty()).then(|| {
            let mut frames: HashMap<_, _> = preview
                .frames
                .iter()
                .map(|(key, frame)| (ShapeId(*key), slide_frame(frame)))
                .collect();
            if let Some(page) = self.presentation.slides().get(self.current) {
                for s in &page.shapes {
                    if let Some(kernova_slides::Binding::Connector { from, to }) = s.binding
                        && (frames.contains_key(&from) || frames.contains_key(&to))
                    {
                        let at = |id| {
                            frames
                                .get(&id)
                                .copied()
                                .or_else(|| page.shape(id).map(|s| s.frame))
                        };
                        if let (Some(a), Some(b)) = (at(from), at(to)) {
                            frames.insert(s.id, kernova_slides::connected_frame(a, b));
                        }
                    }
                }
            }
            frames
        })
    }

    pub(super) fn objects_overlay(&self, marks: TextMarks) -> ObjectsOverlay {
        let selected = self.selected_shapes();
        let moved: HashMap<u64, FrameBox> = self
            .objects
            .preview
            .as_ref()
            .map(|preview| preview.frames.iter().copied().collect())
            .unwrap_or_default();
        let items = self
            .items()
            .into_iter()
            .filter(|item| selected.contains(&ShapeId(item.key)))
            .map(|mut item| {
                if let Some(frame) = moved.get(&item.key) {
                    item.frame = *frame;
                }
                item
            })
            .collect();
        let dragging = self.objects.drag.as_ref().is_some_and(|drag| drag.started);
        let preview = self.objects.preview.as_ref();
        ObjectsOverlay {
            items,
            handles: !dragging,
            guides: preview.map(|p| p.guides.clone()).unwrap_or_default(),
            marquee: self.drawn_box().or_else(|| preview.and_then(|p| p.marquee)),
            // The slide is paper in either look, so the frames keep
            // PowerPoint's greys on it: a dark grey frame, white handles,
            // red guides.
            look: Look {
                accent: gpui_kit::hsla(0.0, 0.0, 0.36, 1.0),
                handle: gpui_kit::white(),
                guide: gpui_kit::hsla(0.0, 0.8, 0.55, 1.0),
                marquee: gpui_kit::hsla(0.0, 0.0, 0.5, 0.14),
            },
            bounds: self.objects.bounds.clone(),
            width: slide_points(&self.presentation).0,
            dragging: self.objects.drag.is_some() || self.is_drawing(),
            marks,
            selecting: self.is_selecting_text(),
        }
    }

    // ----- The pointer ---------------------------------------------------------

    pub(super) fn object_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A press on a 参考线 moves it.
        if self.guide_down(event, cx) {
            window.focus(&self.focus, cx);
            return;
        }
        let Some(view) = self.view() else {
            return;
        };
        let items = self.items();
        let selected: Vec<u64> = self.selected_shapes().iter().map(|id| id.0).collect();
        let at = view.page(event.position);
        let point = (at.x as f32, at.y as f32);
        let held = mods(&event.modifiers, cx);
        let adding = held.shift || held.ctrl;
        let target = frame_edit::hit(&items, &selected, event.position, &view);
        window.focus(&self.focus, cx);
        // While a shape's text is edited, a press in it moves the caret or
        // selects; a press anywhere else stops editing first.
        if let Some(editing) = self.editing_shape() {
            if matches!(target, Hit::Item(key) if key == editing.0) {
                self.text_press(point, held.shift, event.click_count, window, cx);
                return;
            }
            self.stop_editing(cx);
        }
        // With 文本框 or a shape chosen, a press starts drawing it.
        if self.placing().is_some() {
            self.drawing_down(at, cx);
            return;
        }
        // A double click on a shape with text picks the word there.
        if let Hit::Item(key) = target
            && event.click_count >= 2
            && !adding
            && self.shape_on_slide(ShapeId(key)).is_some_and(has_text)
        {
            self.select_shapes(vec![ShapeId(key)], cx);
            self.edit_at(ShapeId(key), point, true, window, cx);
            return;
        }
        let pick = |keys: &[u64]| -> Vec<Item> {
            items
                .iter()
                .filter(|item| keys.contains(&item.key))
                .copied()
                .collect()
        };
        let mut clicked = None;
        let mut text_at = None;
        let gesture = match target {
            Hit::Handle(key, handle) => Gesture::resizing(at, key, handle, pick(&selected)),
            Hit::Item(key) => {
                let id = ShapeId(key);
                if !adding && self.shape_on_slide(id).is_some_and(clicks_into_text) {
                    text_at = Some((id, point));
                }
                let mut chosen = selected.clone();
                if adding {
                    // Shift or Ctrl adds the shape, or takes it away.
                    if let Some(place) = chosen.iter().position(|k| *k == key) {
                        chosen.remove(place);
                        self.select_shapes(chosen.into_iter().map(ShapeId).collect(), cx);
                        return;
                    }
                    chosen.push(key);
                } else if selected.contains(&key) {
                    clicked = Some(id);
                } else {
                    chosen = vec![key];
                }
                self.select_shapes(chosen.iter().copied().map(ShapeId).collect(), cx);
                let mut others: Vec<Item> = items
                    .iter()
                    .filter(|item| !chosen.contains(&item.key))
                    .copied()
                    .collect();
                // The 参考线 too, while they show.
                others.extend(self.guide_items());
                Gesture::moving(at, pick(&chosen), &others, self.page())
            }
            Hit::Empty => {
                if !adding {
                    self.select_shapes(Vec::new(), cx);
                }
                Gesture::marquee(at)
            }
        };
        self.objects.drag = Some(ObjectDrag {
            gesture,
            from: event.position,
            started: false,
            clicked,
            extend: adding,
            text_at,
        });
        self.objects.preview = None;
        cx.notify();
    }

    pub(super) fn object_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_drawing() {
            if let Some(view) = self.view() {
                let at = view.page(event.position);
                let square = event.modifiers.shift;
                if event.pressed_button != Some(MouseButton::Left) {
                    self.drawing_up(at, square, window, cx);
                } else {
                    self.drawing_move(at, square, cx);
                }
            }
            return;
        }
        if self.is_selecting_text() {
            if event.pressed_button != Some(MouseButton::Left) {
                self.text_release();
            } else if let Some(view) = self.view() {
                let at = view.page(event.position);
                self.text_drag((at.x as f32, at.y as f32), window, cx);
            }
            return;
        }
        let Some(drag) = &mut self.objects.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // Let go outside the window.
            self.object_up(event.position, &event.modifiers, window, cx);
            return;
        }
        if !drag.started {
            let gone = event.position - drag.from;
            if f32::from(gone.x).hypot(f32::from(gone.y)) < DRAG_FROM {
                return;
            }
            drag.started = true;
        }
        let Some(view) = self.view() else {
            return;
        };
        let at = view.page(event.position);
        let held = mods(&event.modifiers, cx);
        let Some(drag) = &self.objects.drag else {
            return;
        };
        self.objects.preview = Some(drag.gesture.update(at, held, &view));
        cx.notify();
    }

    pub(super) fn object_up(
        &mut self,
        position: Point<Pixels>,
        modifiers: &Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_drawing() {
            if let Some(view) = self.view() {
                self.drawing_up(view.page(position), modifiers.shift, window, cx);
            }
            return;
        }
        if self.is_selecting_text() {
            self.text_release();
            cx.notify();
        }
        let Some(drag) = self.objects.drag.take() else {
            return;
        };
        let preview = self.objects.preview.take();
        cx.notify();
        if !drag.started {
            if let Some(id) = drag.clicked {
                self.select_shapes(vec![id], cx);
            }
            if let Some((id, at)) = drag.text_at {
                self.edit_at(id, at, false, window, cx);
            }
            return;
        }
        if drag.gesture.is_marquee() {
            let Some(area) = preview.and_then(|preview| preview.marquee) else {
                return;
            };
            let taken = frame_edit::inside(&self.items(), area);
            let mut chosen: Vec<u64> = if drag.extend {
                self.selected_shapes().iter().map(|id| id.0).collect()
            } else {
                Vec::new()
            };
            for key in taken {
                if !chosen.contains(&key) {
                    chosen.push(key);
                }
            }
            self.select_shapes(chosen.into_iter().map(ShapeId).collect(), cx);
            return;
        }
        // The last place the pointer was, with the keys held then.
        let final_preview = self.view().map(|view| {
            drag.gesture
                .update(view.page(position), mods(modifiers, cx), &view)
        });
        let Some(preview) = final_preview.or(preview) else {
            return;
        };
        self.set_frames(&preview.frames, window, cx);
    }

    /// Puts shapes in new frames, as one step.
    fn set_frames(
        &mut self,
        frames: &[(u64, FrameBox)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if frames.is_empty() {
            return;
        }
        let frames: Vec<(ShapeId, Frame)> = frames
            .iter()
            .map(|(key, frame)| (ShapeId(*key), slide_frame(frame)))
            .collect();
        self.try_edit(window, cx, |tx| {
            for (id, frame) in &frames {
                tx.set_frame(*id, *frame)?;
            }
            Ok(())
        });
    }

    /// A right click on the slide: the selected shapes' menu over one of
    /// them, the slide's elsewhere.
    pub(super) fn object_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let Some(view) = self.view() else {
            return;
        };
        let items = self.items();
        let selected: Vec<u64> = self.selected_shapes().iter().map(|id| id.0).collect();
        let over = match frame_edit::hit(&items, &selected, event.position, &view) {
            Hit::Handle(key, _) | Hit::Item(key) => Some(key),
            Hit::Empty => None,
        };
        let position = event.position;
        match over {
            Some(key) => {
                if !selected.contains(&key) {
                    self.select_shapes(vec![ShapeId(key)], cx);
                }
                cx.defer_in(window, move |this, window, cx| {
                    this.open_object_menu(position, window, cx)
                });
            }
            None => {
                self.select_shapes(Vec::new(), cx);
                let keys = self
                    .shown_slide()
                    .map(|slide| vec![slide.id.0])
                    .unwrap_or_default();
                cx.defer_in(window, move |this, window, cx| {
                    this.open_slide_menu(keys, position, window, cx)
                });
            }
        }
    }

    fn open_object_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let shown = cx.entity().downgrade();
        let can_paste = self.can_paste_objects(cx) || self.can_paste_slides(cx);
        // 设置形状格式 or, for pictures alone, 设置图片格式.
        let format = if self
            .selected_on_slide()
            .iter()
            .all(|shape| matches!(shape.kind, kernova_slides::ShapeKind::Picture(_)))
        {
            "设置图片格式…"
        } else {
            "设置形状格式…"
        };
        let builder = move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
            let front = {
                let shown = shown.clone();
                move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
                    menu.item(command(&shown, "置于顶层", |this, window, cx| {
                        this.reorder(ZOrder::Front, window, cx)
                    }))
                    .item(command(
                        &shown,
                        "上移一层",
                        |this, window, cx| this.reorder(ZOrder::Forward, window, cx),
                    ))
                }
            };
            let back = {
                let shown = shown.clone();
                move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
                    menu.item(command(&shown, "置于底层", |this, window, cx| {
                        this.reorder(ZOrder::Back, window, cx)
                    }))
                    .item(command(
                        &shown,
                        "下移一层",
                        |this, window, cx| this.reorder(ZOrder::Backward, window, cx),
                    ))
                }
            };
            menu.item(command(&shown, "剪切 (Ctrl+X)", |this, window, cx| {
                this.cut_objects(&CutObjects, window, cx)
            }))
            .item(command(&shown, "复制 (Ctrl+C)", |this, window, cx| {
                this.copy_objects(&CopyObjects, window, cx)
            }))
            .item(
                command(&shown, "粘贴 (Ctrl+V)", |this, window, cx| {
                    this.paste_objects(&PasteObjects, window, cx)
                })
                .disabled(!can_paste),
            )
            .separator()
            .submenu("置于顶层", front)
            .submenu("置于底层", back)
            .separator()
            .item(command(&shown, format, |this, _, cx| {
                this.open_format_pane("", cx)
            }))
        };
        self.context_menu = Some(PointMenu::open(
            at,
            window,
            cx,
            builder,
            |this, window, cx| {
                this.context_menu = None;
                window.focus(&this.focus, cx);
                cx.notify();
            },
        ));
        cx.notify();
    }

    // ----- The keys ------------------------------------------------------------

    pub(super) fn select_all_objects(
        &mut self,
        _: &SelectAllObjects,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = self
            .shown_slide()
            .map(|slide| slide.shapes.iter().map(|shape| shape.id).collect())
            .unwrap_or_default();
        self.select_shapes(all, cx);
    }

    pub(super) fn clear_objects(
        &mut self,
        _: &ClearObjects,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_shapes(Vec::new(), cx);
    }

    pub(super) fn next_object(&mut self, _: &NextObject, _: &mut Window, cx: &mut Context<Self>) {
        self.step_object(true, cx);
    }

    pub(super) fn previous_object(
        &mut self,
        _: &PreviousObject,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_object(false, cx);
    }

    /// Selects the shape after the selected ones in the slide's order, or
    /// before them, round to the other end.
    fn step_object(&mut self, onward: bool, cx: &mut Context<Self>) {
        let Some(slide) = self.shown_slide() else {
            return;
        };
        let ids: Vec<ShapeId> = slide.shapes.iter().map(|shape| shape.id).collect();
        if ids.is_empty() {
            return;
        }
        let selected = self.selected_shapes();
        let places: Vec<usize> = selected
            .iter()
            .filter_map(|id| ids.iter().position(|each| each == id))
            .collect();
        let count = ids.len();
        let next = match (onward, places.last(), places.first()) {
            (true, Some(last), _) => (last + 1) % count,
            (true, None, _) => 0,
            (false, _, Some(first)) => (first + count - 1) % count,
            (false, _, None) => count - 1,
        };
        self.select_shapes(vec![ids[next]], cx);
    }

    fn nudge(&mut self, dx: f64, dy: f64, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_shapes();
        let frames: Vec<(u64, FrameBox)> = self
            .items()
            .into_iter()
            .filter(|item| selected.contains(&ShapeId(item.key)))
            .map(|item| (item.key, item.frame.moved(Pt::new(dx, dy))))
            .collect();
        self.set_frames(&frames, window, cx);
    }

    pub(super) fn nudge_left(
        &mut self,
        _: &NudgeLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(-NUDGE, 0.0, window, cx);
    }

    pub(super) fn nudge_right(
        &mut self,
        _: &NudgeRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(NUDGE, 0.0, window, cx);
    }

    pub(super) fn nudge_up(&mut self, _: &NudgeUp, window: &mut Window, cx: &mut Context<Self>) {
        self.nudge(0.0, -NUDGE, window, cx);
    }

    pub(super) fn nudge_down(
        &mut self,
        _: &NudgeDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(0.0, NUDGE, window, cx);
    }

    pub(super) fn nudge_left_little(
        &mut self,
        _: &NudgeLeftLittle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(-NUDGE_LITTLE, 0.0, window, cx);
    }

    pub(super) fn nudge_right_little(
        &mut self,
        _: &NudgeRightLittle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(NUDGE_LITTLE, 0.0, window, cx);
    }

    pub(super) fn nudge_up_little(
        &mut self,
        _: &NudgeUpLittle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(0.0, -NUDGE_LITTLE, window, cx);
    }

    pub(super) fn nudge_down_little(
        &mut self,
        _: &NudgeDownLittle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(0.0, NUDGE_LITTLE, window, cx);
    }

    pub(super) fn delete_objects(
        &mut self,
        _: &DeleteObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selected_shapes();
        if selected.is_empty() {
            return;
        }
        self.try_edit(window, cx, |tx| {
            for id in &selected {
                tx.remove_shape(*id)?;
            }
            Ok(())
        });
        self.select_shapes(Vec::new(), cx);
    }

    // ----- Order, alignment, turning --------------------------------------------

    /// Moves the selected shapes in the slide's order, keeping their order
    /// among themselves, as PowerPoint does.
    pub(super) fn reorder(&mut self, order: ZOrder, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_shapes();
        let Some(slide) = self.shown_slide().map(|slide| slide.id) else {
            return;
        };
        if selected.is_empty() {
            return;
        }
        self.try_edit(window, cx, |tx| {
            let order_now = |tx: &kernova_slides::Tx<'_>| -> Vec<ShapeId> {
                tx.presentation()
                    .slide(slide)
                    .map(|slide| slide.shapes.iter().map(|shape| shape.id).collect())
                    .unwrap_or_default()
            };
            match order {
                // Front: back to front, each brought to the front.
                ZOrder::Front => {
                    for id in &selected {
                        tx.reorder_shape(*id, ZOrder::Front)?;
                    }
                }
                ZOrder::Back => {
                    for id in selected.iter().rev() {
                        tx.reorder_shape(*id, ZOrder::Back)?;
                    }
                }
                // One step past the next shape that is not selected.
                ZOrder::Forward => {
                    for id in selected.iter().rev() {
                        let now = order_now(tx);
                        let place = now.iter().position(|each| each == id);
                        let above = place.and_then(|place| now.get(place + 1));
                        if above.is_some_and(|above| !selected.contains(above)) {
                            tx.reorder_shape(*id, ZOrder::Forward)?;
                        }
                    }
                }
                ZOrder::Backward => {
                    for id in &selected {
                        let now = order_now(tx);
                        let place = now.iter().position(|each| each == id);
                        let below = place.and_then(|place| place.checked_sub(1)).map(|b| now[b]);
                        if below.is_some_and(|below| !selected.contains(&below)) {
                            tx.reorder_shape(*id, ZOrder::Backward)?;
                        }
                    }
                }
            }
            Ok(())
        });
    }

    /// Aligns or distributes the selected shapes by their bounds: among
    /// themselves when two or more are selected (three or more to
    /// distribute), on the slide otherwise, as PowerPoint does.
    pub(super) fn align(&mut self, how: Align, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_shapes();
        let items: Vec<Item> = self
            .items()
            .into_iter()
            .filter(|item| selected.contains(&ShapeId(item.key)))
            .collect();
        if items.is_empty() {
            return;
        }
        let bounds: Vec<Rect> = items.iter().map(|item| item.frame.bounds()).collect();
        let distribute = matches!(how, Align::Across | Align::Down);
        let among = if distribute {
            items.len() >= 3
        } else {
            items.len() >= 2
        };
        let area = if among {
            bounds
                .iter()
                .copied()
                .reduce(|a, b| {
                    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                    Rect::new(
                        x,
                        y,
                        a.right().max(b.right()) - x,
                        a.bottom().max(b.bottom()) - y,
                    )
                })
                .unwrap_or_default()
        } else {
            self.page()
        };
        let mut shifts = vec![Pt::default(); items.len()];
        match how {
            Align::Left => shifts
                .iter_mut()
                .zip(&bounds)
                .for_each(|(s, b)| s.x = area.x - b.x),
            Align::Centre => shifts
                .iter_mut()
                .zip(&bounds)
                .for_each(|(s, b)| s.x = area.centre().x - b.centre().x),
            Align::Right => shifts
                .iter_mut()
                .zip(&bounds)
                .for_each(|(s, b)| s.x = area.right() - b.right()),
            Align::Top => shifts
                .iter_mut()
                .zip(&bounds)
                .for_each(|(s, b)| s.y = area.y - b.y),
            Align::Middle => shifts
                .iter_mut()
                .zip(&bounds)
                .for_each(|(s, b)| s.y = area.centre().y - b.centre().y),
            Align::Bottom => shifts
                .iter_mut()
                .zip(&bounds)
                .for_each(|(s, b)| s.y = area.bottom() - b.bottom()),
            Align::Across | Align::Down => {
                let across = how == Align::Across;
                let start = |b: &Rect| if across { b.x } else { b.y };
                let length = |b: &Rect| if across { b.width } else { b.height };
                let mut order: Vec<usize> = (0..items.len()).collect();
                order.sort_by(|a, b| start(&bounds[*a]).total_cmp(&start(&bounds[*b])));
                let total: f64 = bounds.iter().map(length).sum();
                let (from, room) = if across {
                    (area.x, area.width)
                } else {
                    (area.y, area.height)
                };
                let count = order.len();
                // One shape alone goes to the middle of the slide.
                let gap = if count > 1 {
                    (room - total) / (count - 1) as f64
                } else {
                    0.0
                };
                let mut at = if count > 1 {
                    from
                } else {
                    from + (room - total) / 2.0
                };
                for index in order {
                    let shift = at - start(&bounds[index]);
                    if across {
                        shifts[index].x = shift;
                    } else {
                        shifts[index].y = shift;
                    }
                    at += length(&bounds[index]) + gap;
                }
            }
        }
        let frames: Vec<(u64, FrameBox)> = items
            .iter()
            .zip(shifts)
            .filter(|(_, shift)| shift.x.abs() > 1e-9 || shift.y.abs() > 1e-9)
            .map(|(item, shift)| (item.key, item.frame.moved(shift)))
            .collect();
        self.set_frames(&frames, window, cx);
    }

    pub(super) fn turn(&mut self, how: Turn, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_shapes();
        let frames: Vec<(u64, FrameBox)> = self
            .items()
            .into_iter()
            .filter(|item| selected.contains(&ShapeId(item.key)))
            // Tables neither turn nor flip.
            .filter(|item| item.kind != Kind::Upright)
            .map(|item| {
                let mut frame = item.frame;
                match how {
                    Turn::Right => frame.rotation = (frame.rotation + 90.0).rem_euclid(360.0),
                    Turn::Left => frame.rotation = (frame.rotation + 270.0).rem_euclid(360.0),
                    Turn::FlipVertical => frame.flip_v = !frame.flip_v,
                    Turn::FlipHorizontal => frame.flip_h = !frame.flip_h,
                }
                (item.key, frame)
            })
            .collect();
        self.set_frames(&frames, window, cx);
    }

    /// Fits each table's frame to the table as it is drawn, its columns'
    /// widths and its rows' heights, as PowerPoint does on opening a file
    /// that says otherwise: the frame selected is then the table's. The
    /// file is not changed by it, so nothing is to undo or to save.
    pub(super) fn fit_tables(&mut self, window: &Window) {
        if !std::mem::take(&mut self.objects.tables_unfitted) {
            return;
        }
        let mut fitted = Vec::new();
        for (index, slide) in self.presentation.slides().iter().enumerate() {
            for shape in &slide.shapes {
                let ShapeKind::Table(table) = &shape.kind else {
                    continue;
                };
                let width: i64 = table.columns.iter().sum();
                let Some(heights) =
                    table_heights(&self.presentation, index, shape.id, &self.fonts, window)
                else {
                    continue;
                };
                let height = (heights.iter().sum::<f32>() * 12_700.0).round() as i64;
                let frame = shape.frame;
                // Half a point either way is the same.
                let off = |a: i64, b: i64| (a - b).abs() > 6_350;
                if (width > 0 && off(width, frame.width))
                    || (height > 0 && off(height, frame.height))
                {
                    fitted.push((
                        shape.id,
                        Frame {
                            width: if width > 0 { width } else { frame.width },
                            height: if height > 0 { height } else { frame.height },
                            rotation: 0.0,
                            ..frame
                        },
                    ));
                }
            }
        }
        if fitted.is_empty() {
            return;
        }
        let presentation = Rc::make_mut(&mut self.presentation);
        let _ = presentation.edit(Origin::System, |tx| {
            fitted
                .into_iter()
                .try_for_each(|(id, frame)| tx.set_frame(id, frame))
        });
    }

    pub(super) fn bring_to_front(
        &mut self,
        _: &BringToFront,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reorder(ZOrder::Front, window, cx);
    }

    pub(super) fn send_to_back(
        &mut self,
        _: &SendToBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reorder(ZOrder::Back, window, cx);
    }

    pub(super) fn bring_forward(
        &mut self,
        _: &BringForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reorder(ZOrder::Forward, window, cx);
    }

    pub(super) fn send_backward(
        &mut self,
        _: &SendBackward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reorder(ZOrder::Backward, window, cx);
    }

    // ----- The clipboard ---------------------------------------------------------

    pub(super) fn copy_objects(&mut self, _: &CopyObjects, _: &mut Window, cx: &mut Context<Self>) {
        self.put_shapes_on_clipboard(cx);
    }

    pub(super) fn cut_objects(
        &mut self,
        _: &CutObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.put_shapes_on_clipboard(cx) {
            self.delete_objects(&DeleteObjects, window, cx);
        }
    }

    /// Cut, from the ribbon: the selected shapes, or else the chosen
    /// slides.
    pub(super) fn cut_anything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.any_selected() {
            self.cut_objects(&CutObjects, window, cx);
        } else {
            self.cut_slides(&CutSlides, window, cx);
        }
    }

    pub(super) fn copy_anything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.any_selected() {
            self.copy_objects(&CopyObjects, window, cx);
        } else {
            self.copy_slides(&CopySlides, window, cx);
        }
    }

    fn put_shapes_on_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        let selected = self.selected_shapes();
        let Some(slide) = self.shown_slide() else {
            return false;
        };
        let shapes: Vec<Shape> = slide
            .shapes
            .iter()
            .filter(|shape| selected.contains(&shape.id))
            .cloned()
            .collect();
        if shapes.is_empty() {
            return false;
        }
        let images = shapes
            .iter()
            .filter_map(|shape| match &shape.kind {
                ShapeKind::Picture(picture) => Some(picture.image),
                _ => None,
            })
            .filter_map(|id| Some((id, self.presentation.image(id)?.clone())))
            .collect();
        let mut text = shapes
            .iter()
            .map(Shape::plain_text)
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            text = format!("{} 个对象", shapes.len());
        }
        let from = Some(slide.id);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        cx.set_global(ShapeClipboard {
            shapes,
            images,
            text,
            from,
            pasted_back: 0,
        });
        true
    }

    pub(super) fn can_paste_objects(&self, cx: &App) -> bool {
        let Some(copied) = cx.try_global::<ShapeClipboard>() else {
            return false;
        };
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .is_some_and(|text| text == copied.text)
    }

    /// Ctrl+V on the slide: shapes cut or copied in Kernova onto it, or
    /// slides after it.
    pub(super) fn paste_objects(
        &mut self,
        _: &PasteObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_paste_objects(cx) {
            self.paste_slides(&PasteSlides, window, cx);
            return;
        }
        let Some(slide) = self.shown_slide().map(|slide| slide.id) else {
            return;
        };
        let (shapes, images, offset) = {
            let copied = cx.global::<ShapeClipboard>();
            let back = copied.from == Some(slide);
            let times = if back { copied.pasted_back + 1 } else { 0 };
            (
                copied.shapes.clone(),
                copied.images.clone(),
                COPY_OFFSET * f64::from(times),
            )
        };
        if self.add_copies(slide, shapes, images, offset, window, cx) {
            let copied = cx.global_mut::<ShapeClipboard>();
            if copied.from == Some(slide) {
                copied.pasted_back += 1;
            }
        }
    }

    pub(super) fn duplicate_objects(
        &mut self,
        _: &DuplicateObjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selected_shapes();
        let Some(slide) = self.shown_slide() else {
            return;
        };
        let id = slide.id;
        let shapes: Vec<Shape> = slide
            .shapes
            .iter()
            .filter(|shape| selected.contains(&shape.id))
            .cloned()
            .collect();
        if !shapes.is_empty() {
            self.add_copies(id, shapes, HashMap::new(), COPY_OFFSET, window, cx);
        }
    }

    /// Adds copies of `shapes` in front of the slide's others, `offset`
    /// points right and down, with `images` for their pictures, and selects
    /// them.
    fn add_copies(
        &mut self,
        slide: SlideId,
        shapes: Vec<Shape>,
        images: HashMap<ImageId, ImageData>,
        offset: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shift = emu(offset);
        let added = self.try_edit(window, cx, |tx| {
            let mut ids = HashMap::new();
            for (old, data) in images {
                ids.insert(old, tx.add_image(data)?);
            }
            let mut added = Vec::new();
            for mut shape in shapes {
                if let ShapeKind::Picture(picture) = &mut shape.kind
                    && let Some(id) = ids.get(&picture.image)
                {
                    picture.image = *id;
                }
                shape.frame.x += shift;
                shape.frame.y += shift;
                added.push(tx.add_shape(slide, shape)?);
            }
            Ok(added)
        });
        match added {
            Some(added) => {
                self.select_shapes(added, cx);
                true
            }
            None => false,
        }
    }
}
