//! A number field with two small arrows on its right, as PowerPoint's
//! 设置形状格式 has them: typed over, or stepped with the arrows (held,
//! they keep stepping), the up and down keys, or the wheel while the
//! field has the focus. It takes only a number in its range, and says
//! what that is under it when the number typed is not one.
//!
//! The kit's own number input steps by plus and minus buttons either side
//! and knows no units; neo-ui 0.4 brings one of its own, which this gives
//! way to then.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::base::input::{Enter, Escape, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::base::{
    Align, ElementExt as _, POPUP_PRIORITY, Placement, Positioner, TestSupportExt as _,
    layer_priority,
};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_look::CAPTION;
use neo_ui::Input;

use super::{OnNumber, parse_number, with_unit};
use crate::looks::Setting;

/// How long an arrow is held before it steps again, and then how often.
const FIRST_REPEAT: Duration = Duration::from_millis(400);
const REPEAT: Duration = Duration::from_millis(60);

/// How far the wheel goes for a step, in pixels, when it says pixels.
const WHEEL_STEP: f32 = 24.0;

/// Wheel steps this close together are one step to undo.
const WHEEL_BURST: Duration = Duration::from_millis(700);

/// What a number field keeps between frames: its text, whether the user
/// is changing it, and what the arrows and the wheel are doing.
struct Memory {
    field: Entity<InputState>,
    /// The owner's text the field last showed.
    shown: Option<SharedString>,
    /// The user has changed the text since.
    edited: bool,
    error: Option<SharedString>,
    /// The number there is, as the owner gave it last.
    value: f32,
    numbers: Numbers,
    on_change: Option<OnNumber>,
    /// An arrow held down, stepping on.
    holding: Option<Task<()>>,
    /// The wheel's last step and the step it makes for undo, and what it
    /// has moved since a step.
    wheel: Option<(Instant, Setting)>,
    wheeled: f32,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    _field_events: Subscription,
}

/// The numbers a field can take.
#[derive(Clone, Copy)]
struct Numbers {
    least: f32,
    most: f32,
    step: f32,
    places: usize,
    unit: &'static str,
}

impl Numbers {
    fn text(&self, value: f32) -> SharedString {
        with_unit(value, self.places, self.unit).into()
    }

    /// What is wrong with a number typed outside the range.
    fn wrong(&self) -> SharedString {
        format!(
            "请填 {} 到 {} 之间的数",
            self.text(self.least),
            self.text(self.most)
        )
        .into()
    }

    /// The number `typed` stands for, if it is one in the range.
    fn read(&self, typed: &str) -> Result<f32, SharedString> {
        let value = parse_number(typed, self.unit).ok_or_else(|| self.wrong())?;
        if value < self.least - f32::EPSILON || value > self.most + f32::EPSILON {
            return Err(self.wrong());
        }
        Ok(value.clamp(self.least, self.most))
    }

    /// One step up or down from `value`, onto the steps' grid first, as
    /// far as the range goes.
    fn stepped(&self, value: f32, up: bool) -> f32 {
        let step = self.step.max(f32::EPSILON);
        let on_grid = (value / step).round() * step;
        let next = if up {
            if on_grid > value + step / 100.0 {
                on_grid
            } else {
                on_grid + step
            }
        } else if on_grid < value - step / 100.0 {
            on_grid
        } else {
            on_grid - step
        };
        next.clamp(self.least, self.most)
    }
}

impl Memory {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx));
        let events = cx.subscribe_in(
            &field,
            window,
            |this, field, event, window, cx| match event {
                InputEvent::Change => {
                    this.edited = true;
                    this.error = None;
                    cx.notify();
                }
                InputEvent::Focus => {
                    field.update(cx, |field, cx| field.select_all(window, cx));
                }
                InputEvent::Blur => {
                    this.holding = None;
                    if this.edited {
                        this.commit(window, cx);
                    }
                }
                InputEvent::PressEnter { .. } => this.commit(window, cx),
            },
        );
        Self {
            field,
            shown: None,
            edited: false,
            error: None,
            value: 0.0,
            numbers: Numbers {
                least: 0.0,
                most: 0.0,
                step: 1.0,
                places: 0,
                unit: "",
            },
            on_change: None,
            holding: None,
            wheel: None,
            wheeled: 0.0,
            anchor: Rc::default(),
            _field_events: events,
        }
    }

    /// Hands the typed number on, or says what is wrong with it.
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.field.read(cx).value();
        match self.numbers.read(&typed) {
            Ok(value) => {
                self.edited = false;
                self.error = None;
                self.shown = None;
                self.value = value;
                if let Some(on_change) = self.on_change.clone() {
                    on_change(value, None, window, cx);
                }
            }
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// Steps the number up or down: from what is typed, where it is a
    /// number, and from the owner's value otherwise.
    fn step(
        &mut self,
        up: bool,
        setting: Option<Setting>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = self.field.read(cx).value();
        let from = if self.edited {
            self.numbers.read(&typed).unwrap_or(self.value)
        } else {
            self.value
        };
        let value = self.numbers.stepped(from, up);
        let text = self.numbers.text(value);
        self.field
            .update(cx, |field, cx| field.set_value(text.clone(), window, cx));
        self.edited = false;
        self.error = None;
        self.shown = Some(text);
        if (value - self.value).abs() > f32::EPSILON || from != self.value {
            self.value = value;
            if let Some(on_change) = self.on_change.clone() {
                on_change(value, setting, window, cx);
            }
        }
        cx.notify();
    }

    /// Puts the owner's value in the field, giving up what was typed.
    fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.numbers.text(self.value);
        self.field
            .update(cx, |field, cx| field.set_value(text.clone(), window, cx));
        self.shown = Some(text);
        self.edited = false;
        self.error = None;
        cx.notify();
    }
}

/// A number field, its arrows on its right.
#[derive(IntoElement)]
pub(crate) struct Stepper {
    id: SharedString,
    label: &'static str,
    value: f32,
    numbers: Numbers,
    on_change: Option<OnNumber>,
}

impl Stepper {
    pub(super) fn new(
        id: SharedString,
        label: &'static str,
        value: f32,
        (least, most, step, places, unit): (f32, f32, f32, usize, &'static str),
        on_change: Option<OnNumber>,
    ) -> Self {
        Stepper {
            id,
            label,
            value,
            numbers: Numbers {
                least,
                most,
                step,
                places,
                unit,
            },
            on_change,
        }
    }
}

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let key = ElementId::Name(id.clone());
        let memory = window.use_keyed_state((key.clone(), "number-memory"), cx, |window, cx| {
            Memory::new(window, cx)
        });
        let text = self.numbers.text(self.value);
        // Follow the owner, unless the user is changing the text.
        memory.update(cx, |memory, cx| {
            memory.numbers = self.numbers;
            memory.on_change = self.on_change.clone();
            memory.value = self.value;
            if !memory.edited && memory.shown.as_ref() != Some(&text) {
                memory
                    .field
                    .update(cx, |field, cx| field.set_value(text.clone(), window, cx));
                memory.shown = Some(text.clone());
            }
        });
        let (field, error, anchor) = {
            let memory = memory.read(cx);
            (
                memory.field.clone(),
                memory.error.clone(),
                memory.anchor.clone(),
            )
        };
        let focus = field.read(cx).focus_handle(cx);
        let focused = focus.is_focused(window);
        let theme = cx.theme();
        let (danger, quiet, foreground, wash) = (
            theme.danger,
            theme.muted_foreground,
            theme.foreground,
            theme.muted,
        );
        let at_least = self.value <= self.numbers.least + f32::EPSILON;
        let at_most = self.value >= self.numbers.most - f32::EPSILON;

        let arrow = |up: bool, stop: bool| {
            let memory = memory.clone();
            let released = memory.clone();
            let let_go = memory.clone();
            let focus = focus.clone();
            div()
                .id(SharedString::from(format!(
                    "{id}-{}",
                    if up { "up" } else { "down" }
                )))
                .test_support()
                .role(Role::Button)
                .aria_label(if up { "增大" } else { "减小" })
                .flex_1()
                .w(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .when(!stop, |this| {
                    this.cursor_pointer().hover(move |style| style.bg(wash))
                })
                .child(
                    Icon::new(if up {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .size(px(12.))
                    .text_color(if stop {
                        quiet.opacity(0.35)
                    } else {
                        foreground.opacity(0.75)
                    }),
                )
                // Pressed, the focus goes to the text, so the keys and the
                // wheel go on from there; held, it steps on.
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    focus.focus(window, cx);
                    Setting::grabbed(cx);
                    let setting = Some(Setting::now("number-field", cx));
                    memory.update(cx, |memory, cx| {
                        memory.step(up, setting, window, cx);
                        let again = cx.entity().downgrade();
                        memory.holding = Some(window.spawn(cx, async move |cx| {
                            let mut wait = FIRST_REPEAT;
                            loop {
                                cx.background_executor().timer(wait).await;
                                wait = REPEAT;
                                let stepped = again.update_in(cx, |memory, window, cx| {
                                    memory.step(up, setting, window, cx);
                                });
                                if stepped.is_err() {
                                    break;
                                }
                            }
                        }));
                    });
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    released.update(cx, |memory, _| memory.holding = None);
                })
                .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                    let_go.update(cx, |memory, _| memory.holding = None);
                })
        };
        let arrows = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h(px(24.))
            .mr(px(-6.))
            .child(arrow(true, at_most))
            .child(arrow(false, at_least));

        let mut input = Input::new(&field)
            .small()
            .accessibility_label(self.label)
            .suffix(arrows);
        if error.is_some() {
            input = input.border_color(danger);
        }

        // Said while the field has the focus, under it.
        let said_wrong = error.filter(|_| focused).map(|message| {
            deferred(
                Positioner::side(anchor.get())
                    .placement(Placement::Bottom)
                    .align(Align::Start)
                    .offset(px(4.))
                    .margin(px(8.))
                    .child(
                        neo_ui::floating(cx)
                            .id((key.clone(), "number-error"))
                            .test_support()
                            .role(Role::Alert)
                            .aria_label(message.clone())
                            .max_w(rems(20.))
                            .px_2()
                            .py_1()
                            .text_size(CAPTION)
                            .text_color(danger)
                            .child(message),
                    ),
            )
            .with_priority(layer_priority(POPUP_PRIORITY))
        });

        let up = memory.clone();
        let down = memory.clone();
        let enter = memory.clone();
        let escape = memory.clone();
        let wheel = memory.clone();
        div()
            .id(id.clone())
            .w_full()
            .min_w_0()
            .on_prepaint(move |bounds, _, _| anchor.set(bounds))
            .capture_action(move |_: &MoveUp, window, cx| {
                cx.stop_propagation();
                up.update(cx, |memory, cx| memory.step(true, None, window, cx));
            })
            .capture_action(move |_: &MoveDown, window, cx| {
                cx.stop_propagation();
                down.update(cx, |memory, cx| memory.step(false, None, window, cx));
            })
            .capture_action(move |enter_key: &Enter, window, cx| {
                if enter_key.secondary || enter_key.shift {
                    return;
                }
                cx.stop_propagation();
                enter.update(cx, |memory, cx| memory.commit(window, cx));
            })
            .capture_action(move |_: &Escape, window: &mut Window, cx: &mut App| {
                let edited = {
                    let memory = escape.read(cx);
                    memory.edited || memory.error.is_some()
                };
                if edited {
                    cx.stop_propagation();
                    escape.update(cx, |memory, cx| memory.revert(window, cx));
                }
            })
            // The wheel steps the number only while the field has the
            // focus; over a field it does not, the pane scrolls on.
            .on_scroll(
                move |event: &ScrollEvent, window: &mut Window, cx: &mut App| {
                    if !wheel
                        .read(cx)
                        .field
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    let moved = match event.delta {
                        ScrollDelta::Lines(lines) => lines.y,
                        ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / WHEEL_STEP,
                        ScrollDelta::Pages(pages) => pages.y,
                    };
                    wheel.update(cx, |memory, cx| {
                        memory.wheeled += moved;
                        while memory.wheeled.abs() >= 1.0 {
                            let up = memory.wheeled > 0.0;
                            memory.wheeled -= memory.wheeled.signum();
                            let now = Instant::now();
                            let setting = match memory.wheel {
                                Some((last, setting)) if now - last < WHEEL_BURST => setting,
                                _ => {
                                    Setting::grabbed(cx);
                                    Setting::now("number-field", cx)
                                }
                            };
                            memory.wheel = Some((now, setting));
                            memory.step(up, Some(setting), window, cx);
                        }
                    });
                },
            )
            .child(
                div()
                    .id((key.clone(), "number-field"))
                    .test_support()
                    .w_full()
                    .child(input),
            )
            .children(said_wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::Numbers;

    const POINTS: Numbers = Numbers {
        least: 0.0,
        most: 200.0,
        step: 0.25,
        places: 2,
        unit: "磅",
    };

    #[::core::prelude::v1::test]
    fn a_step_goes_onto_the_grid_first_and_stops_at_the_ends() {
        assert_eq!(POINTS.stepped(0.75, true), 1.0);
        assert_eq!(POINTS.stepped(0.75, false), 0.5);
        assert_eq!(POINTS.stepped(0.6, true), 0.75, "onto the grid");
        assert_eq!(POINTS.stepped(0.6, false), 0.5, "onto the grid");
        assert_eq!(POINTS.stepped(0.0, false), 0.0);
        assert_eq!(POINTS.stepped(200.0, true), 200.0);
    }

    #[::core::prelude::v1::test]
    fn a_number_is_taken_only_in_its_range() {
        assert_eq!(POINTS.read("10 磅"), Ok(10.0));
        assert_eq!(POINTS.read("10"), Ok(10.0));
        assert_eq!(
            POINTS.read("三百").unwrap_err().as_ref(),
            "请填 0 磅 到 200 磅 之间的数"
        );
        assert!(POINTS.read("201").is_err());
    }
}
