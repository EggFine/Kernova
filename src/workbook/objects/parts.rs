//! Inside a chart: once it is selected, a click picks one of its parts, the
//! arrow keys go from part to part, Esc goes back out, Delete takes the part
//! away, a drag puts it elsewhere, and a title is typed over in place. A
//! pointer that rests on a part is told what it is.

use super::super::WorkbookWindow;
use super::pane::Pane;
use super::{Trial, item};
use crate::charts::{self, ChartHost as _, MOST_TRIED, PartDrag, Press, Purpose, size_of};
use crate::frame_edit::{Mods, Pt, View};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use kernova_chart::pick::Step;
use kernova_chart::{Chart, Part, Picture};
use kernova_drawing::Rect;
use kernova_editor::chart_view::ChartSketch;
use kernova_editor::sheet_view::{SheetNumerals, SheetObjects};
use kernova_sheet::{ObjectId, ObjectKind};
use neo_ui::{Input, Toast, Tooltip};
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer rests on a part before it is told what it is.
const REST: Duration = Duration::from_millis(500);
/// How far the pointer goes before a press becomes a drag, and before what
/// it was told goes away.
const STIR: f64 = 4.0;

actions!(kernova_workbook_chart_parts, [EnterPart, TypeInPart]);

/// The parts of the selected chart, as the window knows them.
#[derive(Default)]
pub(super) struct Parts {
    /// The part picked in the chart selected; the chart as a whole when
    /// `None`.
    picked: Option<(ObjectId, Part)>,
    /// What it is called.
    pub(super) said: Option<SharedString>,
    pub(super) drag: Option<Dragged>,
    /// What the pointer rests on, and the wait until it is told.
    tip: Option<(Point<Pixels>, AnyView)>,
    resting: Option<Task<()>>,
    typing: Option<Typing>,
}

/// A press on a part, and the drag it may become.
pub(super) struct Dragged {
    id: ObjectId,
    drag: PartDrag,
    /// The chart as it was, with its data.
    chart: Rc<Chart>,
    picture: Rc<Picture>,
    view: View,
    start: Point<Pixels>,
    /// Where the part is shown now.
    pub(super) to: Rect,
    pub(super) started: bool,
    /// Whether the title was picked before, so that a click types in it.
    types: bool,
}

/// A title being typed over.
struct Typing {
    id: ObjectId,
    part: Part,
    input: Entity<InputState>,
    /// What was there, and where on the chart.
    before: String,
    frame: Rect,
    /// How large its letters are, in points.
    letters: f32,
    _events: Subscription,
}

impl Parts {
    /// Another selection, or another sheet.
    pub(super) fn leave(&mut self) {
        *self = Parts::default();
    }

    /// Whether a title is being typed over.
    pub(super) fn types(&self) -> bool {
        self.typing.is_some()
    }

    /// Where a drag under way has the part picked.
    pub(super) fn pulled(&self) -> Option<Rect> {
        let drag = self.drag.as_ref().filter(|drag| drag.started);
        drag.map(|drag| drag.to)
    }
}

fn far(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (a - b).magnitude() >= STIR
}

impl WorkbookWindow {
    /// The chart selected and the part picked in it.
    pub(super) fn picked_part(&self, cx: &App) -> Option<(ObjectId, Part)> {
        let id = self.chosen_chart(cx)?;
        let picked = self.objects.parts.picked.filter(|(of, _)| *of == id);
        Some(picked.unwrap_or((id, Part::Area)))
    }

    /// A chart with its data, as it is laid out.
    pub(super) fn laid_chart(
        &self,
        id: ObjectId,
        window: &Window,
        cx: &App,
    ) -> Option<(Rc<Chart>, Rc<Picture>)> {
        let grid = self.sheet_grid(cx);
        let objects = SheetObjects {
            workbook: &grid.workbook,
            state: grid.changes(),
            pictures: &self.objects.pictures,
            fonts: &self.objects.fonts,
        };
        objects.chart(id, window)
    }

    /// Where a chart's points are on the screen in a pane.
    fn view_of(&self, id: ObjectId, pane: &Pane, cx: &App) -> Option<View> {
        let sheet = self.sheet_grid(cx).current_sheet();
        let frame = pane.local(&item(sheet, sheet.object(id)?)).frame;
        let origin = pane.view.screen(Pt::new(frame.x, frame.y));
        Some(charts::chart_view(origin, pane.view.scale))
    }

    /// Picks a part of the chart selected.
    pub(super) fn pick_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chosen_chart(cx) else {
            return;
        };
        let parts = &mut self.objects.parts;
        parts.picked = (part != Part::Area).then_some((id, part));
        parts.tip = None;
        let laid = self.laid_chart(id, window, cx);
        let said = laid.map(|(chart, _)| {
            charts::part_name(
                &chart,
                part,
                &SheetNumerals {
                    from_1904: chart.date1904,
                },
            )
            .into()
        });
        self.objects.parts.said = said;
        cx.notify();
    }

    /// Changes a chart, as one step.
    pub(super) fn edit_chart(
        &mut self,
        id: ObjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Chart),
    ) {
        self.edit_objects(window, cx, |tx| {
            tx.update_object(id, |object| {
                if let ObjectKind::Chart(chart) = &mut object.kind {
                    edit(chart);
                }
                Ok(())
            })
        });
    }

    // ----- The pointer -----------------------------------------------------

    /// A press inside the chart selected: whether one of its parts takes it,
    /// rather than the chart as a whole.
    pub(super) fn part_down(
        &mut self,
        event: &MouseDownEvent,
        pane: &Pane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, picked)) = self.picked_part(cx) else {
            return false;
        };
        let Some(view) = self.view_of(id, pane, cx) else {
            return false;
        };
        let Some((chart, picture)) = self.laid_chart(id, window, cx) else {
            return false;
        };
        let (part, press) = charts::press(&picture, picked, event.position, &view);
        self.pick_part(part, window, cx);
        let drag = match press {
            Press::Chart => return false,
            Press::Part(drag) => drag,
        };
        if event.click_count > 1 && chart.title_at(part).is_some() {
            self.type_in_part(None, window, cx);
            return true;
        }
        let types = picked == part && chart.title_at(part).is_some();
        self.objects.parts.drag = drag.map(|drag| Dragged {
            id,
            to: drag.from,
            drag,
            chart,
            picture,
            view,
            start: event.position,
            started: false,
            types,
        });
        true
    }

    /// Picks the part under the pointer for the menu that opens there.
    pub(super) fn pick_part_at(
        &mut self,
        at: Point<Pixels>,
        pane: &Pane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, picked)) = self.picked_part(cx) else {
            return;
        };
        let view = self.view_of(id, pane, cx);
        if let (Some(view), Some((_, picture))) = (view, self.laid_chart(id, window, cx)) {
            let (part, _) = charts::press(&picture, picked, at, &view);
            self.pick_part(part, window, cx);
        }
    }

    /// The part follows the pointer; the chart is shown as it becomes, or
    /// only the part's frame where that would take too long.
    pub(super) fn part_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Let go outside the window.
            self.part_up(window, cx);
            return;
        }
        let Some(drag) = &mut self.objects.parts.drag else {
            return;
        };
        if !drag.started && !far(event.position, drag.start) {
            return;
        }
        let starts = !std::mem::replace(&mut drag.started, true);
        let held = Mods {
            shift: event.modifiers.shift,
            ctrl: event.modifiers.secondary(cx) && drag.drag.resizes(),
            alt: true,
        };
        let size = (drag.picture.width, drag.picture.height);
        drag.to = drag.drag.to(event.position, held, &drag.view, size);
        let (id, from, to, part) = (drag.id, drag.drag.from, drag.to, drag.drag.part);
        let tried = (size_of(&drag.chart) <= MOST_TRIED).then(|| {
            let mut chart = (*drag.chart).clone();
            chart.put(&drag.picture, part, from, to);
            chart
        });
        if starts {
            self.pick_part(part, window, cx);
        }
        if let Some(chart) = tried {
            let look = self.chart_look(Purpose::Change, cx);
            let theme = self.sheet_grid(cx).workbook.theme();
            let sketch = ChartSketch::new(
                &chart,
                look.size,
                &theme.palette(),
                (&look.family.0, &look.family.1),
                &look.fonts,
                window.text_system(),
            );
            self.objects.trial = Some(Trial {
                sketch,
                frame: Default::default(),
                instead: Some(id),
            });
        }
        cx.notify();
    }

    pub(super) fn part_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.objects.parts.drag.take() else {
            return;
        };
        self.objects.trial = None;
        cx.notify();
        if !drag.started {
            if drag.types {
                self.type_in_part(None, window, cx);
            }
            return;
        }
        self.edit_chart(drag.id, window, cx, |chart| {
            chart.put(&drag.picture, drag.drag.part, drag.drag.from, drag.to);
        });
    }

    /// Lets go of a part without putting it anywhere: whether there was one.
    pub(super) fn drop_part(&mut self, cx: &mut Context<Self>) -> bool {
        let dropped = self.objects.parts.drag.take().is_some();
        if dropped {
            self.objects.trial = None;
            cx.notify();
        }
        dropped
    }

    /// The pointer moves over the sheet with no button held: once it rests
    /// on a chart, it is told what it is on.
    pub(super) fn part_hover(
        &mut self,
        at: Point<Pixels>,
        over: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parts = &mut self.objects.parts;
        match &parts.tip {
            Some((told_at, _)) if over && !far(*told_at, at) => return,
            Some(_) => {
                parts.tip = None;
                cx.notify();
            }
            None => {}
        }
        let busy = parts.typing.is_some() || self.context_menu.is_some();
        let on_chart = over && !busy && self.chart_at(at, cx).is_some();
        self.objects.parts.resting = on_chart.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(REST).await;
                let _ = this.update_in(cx, |this, window, cx| this.tell_part(at, window, cx));
            })
        });
    }

    /// The chart in front at a place of the screen.
    fn chart_at(&self, at: Point<Pixels>, cx: &App) -> Option<(ObjectId, Pane)> {
        let (pane, hit) = self.pressed(at, cx)?;
        let crate::frame_edit::Hit::Item(key) = hit else {
            return None;
        };
        let sheet = self.sheet_grid(cx).current_sheet();
        let id = ObjectId(key);
        sheet.object(id)?.chart().map(|_| (id, pane))
    }

    fn tell_part(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.objects.parts.resting = None;
        let Some((id, pane)) = self.chart_at(at, cx) else {
            return;
        };
        let Some(view) = self.view_of(id, &pane, cx) else {
            return;
        };
        let Some((chart, picture)) = self.laid_chart(id, window, cx) else {
            return;
        };
        let part = charts::under(&picture, at, &view);
        let lines = charts::part_tip(
            &chart,
            part,
            &SheetNumerals {
                from_1904: chart.date1904,
            },
        );
        let tip = Tooltip::new(lines.join("\n")).build(window, cx);
        self.objects.parts.tip = Some((at, tip));
        cx.notify();
    }

    // ----- The keys --------------------------------------------------------

    /// Esc: from a part to what it is part of, and on to the chart. `false`
    /// when no part is picked.
    pub(super) fn leave_part(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.picked_part(cx) {
            Some((_, part)) if part != Part::Area => {
                self.pick_part(part.outer().unwrap_or(Part::Area), window, cx);
                true
            }
            _ => false,
        }
    }

    /// An arrow key while a part is picked: the next part. `false` when none
    /// is, and the keys move the chart.
    pub(super) fn step_part(
        &mut self,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, part)) = self.picked_part(cx).filter(|(_, part)| *part != Part::Area) else {
            return false;
        };
        if let Some((_, picture)) = self.laid_chart(id, window, cx) {
            let mut next = picture.step(part, step);
            // The chart itself is Esc's, or the next arrow would move it.
            if next == Part::Area {
                next = picture.step(next, step);
            }
            self.pick_part(next, window, cx);
        }
        true
    }

    /// Ctrl with an arrow key: the part picked goes a pixel that way.
    /// `false` when none is picked.
    pub(super) fn nudge_part(
        &mut self,
        (dx, dy): (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, part)) = self.picked_part(cx).filter(|(_, part)| *part != Part::Area) else {
            return false;
        };
        let laid = self.laid_chart(id, window, cx).filter(|_| part.moves());
        if let Some((_, picture)) = laid
            && let Some(from) = picture.frame_of(part)
        {
            let points = |pixels: f64| pixels as f32 / kernova_editor::layout::PX_PER_PT;
            let to = Rect {
                x: from.x + points(dx),
                y: from.y + points(dy),
                ..from
            };
            self.edit_chart(id, window, cx, |chart| {
                chart.put(&picture, part, from, to);
            });
        }
        true
    }

    /// Enter: into the chart selected, and into the words of a title picked.
    pub(super) fn enter_part(
        &mut self,
        _: &EnterPart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, part)) = self.picked_part(cx) else {
            return;
        };
        if part != Part::Area {
            self.type_in_part(None, window, cx);
        } else if let Some((_, picture)) = self.laid_chart(id, window, cx) {
            let first = picture.step(Part::Area, Step::Up);
            self.pick_part(first, window, cx);
        }
    }

    pub(super) fn type_in_picked(
        &mut self,
        _: &TypeInPart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.type_in_part(None, window, cx);
    }

    /// Delete with a part picked: the part goes. `false` when none is, and
    /// the chart goes.
    pub(super) fn delete_part(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((id, part)) = self.picked_part(cx).filter(|(_, part)| *part != Part::Area) else {
            return false;
        };
        let sheet = self.sheet_grid(cx).current_sheet();
        let chart = sheet.object(id).and_then(|object| object.chart());
        if !chart.is_some_and(|chart| chart.can_remove(part)) {
            let why = match part {
                Part::Point(..) => {
                    "一个点不能单独删掉。按一次 Esc 选中整个系列，再按 Delete 删除。"
                }
                Part::PlotArea => "绘图区删不掉。要删掉整张图表，先按 Esc 选中图表。",
                _ => "这一块删不掉。",
            };
            self.notify(Toast::info(why), window, cx);
            return true;
        }
        self.edit_chart(id, window, cx, |chart| {
            chart.remove(part);
        });
        // On to what it was part of, or back to the chart.
        self.pick_part(part.outer().unwrap_or(Part::Area), window, cx);
        true
    }

    // ----- Typing in a title -----------------------------------------------

    /// Types over the title picked, beginning with `typed` when that is what
    /// started it.
    pub(super) fn type_in_part(
        &mut self,
        typed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, part)) = self.picked_part(cx) else {
            return;
        };
        let Some((chart, picture)) = self.laid_chart(id, window, cx) else {
            return;
        };
        if chart.title_at(part).is_none() {
            return;
        }
        let Some(frame) = picture.frame_of(part) else {
            return;
        };
        let before = picture.words_of(part);
        let shown = typed.map_or(before.clone(), str::to_owned);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                this.end_typing(true, window, cx);
                this.focus_sheet(window, cx);
            }
            // What was pressed instead has the keys now.
            InputEvent::Blur if window.is_window_active() => this.end_typing(true, window, cx),
            _ => {}
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            if typed.is_none() {
                input.select_all(window, cx);
            }
        });
        self.objects.parts.tip = None;
        self.objects.parts.typing = Some(Typing {
            id,
            part,
            input,
            before,
            frame,
            letters: picture.letters_of(part).unwrap_or(12.0),
            _events: events,
        });
        cx.notify();
    }

    /// Ends typing in a title: what was typed is kept, or not.
    pub(super) fn end_typing(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = self.objects.parts.typing.take() else {
            return;
        };
        let text = typing.input.read(cx).value().to_string();
        if keep && text != typing.before {
            self.edit_chart(typing.id, window, cx, |chart| {
                chart.type_over(typing.part, &text);
            });
            if text.trim().is_empty() {
                self.pick_part(Part::Area, window, cx);
            }
        }
        cx.notify();
    }

    /// What lies over the objects: the title typed in, and what the pointer
    /// rests on.
    pub(super) fn over_parts(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut over = Vec::new();
        let origin = self.sheet_bounds.get().origin;
        if let Some(typing) = &self.objects.parts.typing
            && let Some((at, letters)) = self.typing_at(typing, cx)
        {
            let theme = cx.theme();
            let (ground, edge, words) = (theme.popover, theme.primary, theme.foreground);
            over.push(
                div()
                    .id("chart-title-typing")
                    .absolute()
                    .left(at.origin.x - origin.x)
                    .top(at.origin.y - origin.y)
                    .w(at.size.width)
                    .h(at.size.height)
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(edge)
                    .bg(ground)
                    .text_color(words)
                    .text_size(letters)
                    .occlude()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            this.end_typing(false, window, cx);
                            this.focus_sheet(window, cx);
                        }
                    }))
                    .child(
                        Input::new(&typing.input)
                            .plain()
                            .accessibility_label("标题的文字"),
                    )
                    .into_any_element(),
            );
        }
        if let Some((at, tip)) = &self.objects.parts.tip {
            let tip = anchored().position(*at).snap_to_window().child(tip.clone());
            over.push(deferred(tip).with_priority(1).into_any_element());
        }
        over
    }

    /// Where a title is typed, and how large: over it, in letters like its
    /// own, and wide enough for a few words more.
    fn typing_at(&self, typing: &Typing, cx: &App) -> Option<(Bounds<Pixels>, Pixels)> {
        let pane = *self.objects.panes.borrow().last()?;
        let view = self.view_of(typing.id, &pane, cx)?;
        let frame = typing.frame;
        let centre = view.screen(Pt::new(
            f64::from(frame.x + frame.width / 2.0),
            f64::from(frame.y + frame.height / 2.0),
        ));
        let (long, short) = (frame.width.max(frame.height), frame.width.min(frame.height));
        let letters = (typing.letters * view.scale).clamp(12.0, 48.0);
        let wide = px((long * view.scale + 48.0).clamp(160.0, 480.0));
        let high = px((short * view.scale).max(letters * 1.45 + 8.0));
        let corner = centre - point(wide / 2.0, high / 2.0);
        Some((Bounds::new(corner, size(wide, high)), px(letters)))
    }
}
