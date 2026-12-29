//! 幻灯片放映: the presentation full screen on its window's display, as
//! PowerPoint shows it. 从头开始 (F5) or 从当前幻灯片开始 (Shift+F5); a
//! click, Space, Enter, the arrow keys, Page Down and Page Up or the wheel
//! page through it, hidden slides left out; Home and End go to the first
//! and the last; B and W black or white the screen out; a number and Enter
//! go to that slide, hidden or not; a click on linked text opens the link.
//! After the last slide comes 放映结束，单击鼠标退出。, and Esc ends the
//! show at any time, the window then showing the slide the show was on.
//! The pointer hides after three seconds still, and shows when it moves.
//! A slide with a transition (切换) comes on with it when the show goes
//! forward to it, and one set to go on after a time (设置自动换片时间) goes
//! on by itself; one not set to go on with a click (单击鼠标时) waits for
//! the keyboard. The slide shown and the one after it are drawn ahead as
//! pictures, so a transition moves and fades whole pages.

use super::PresentationWindow;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::drawing::page::{SlideDrawing, SlideImage};
use kernova_editor::fonts::FontBook;
use kernova_editor::slide_view::{
    SlideOptions, SlidePictures, link_at_step, paint_slide_with, slide_points,
};
use kernova_slides::{Effect, Presentation, Side, Way};
use neo_ui::ribbon::{RibbonButton, RibbonGroup};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

actions!(
    kernova_show,
    [
        StartFromBeginning,
        StartFromCurrent,
        StartPresenterView,
        ShowNext,
        ShowPrevious,
        ShowFirst,
        ShowLast,
        ShowBlack,
        ShowWhite,
        EndShow
    ]
);

pub(super) const SHOW_CONTEXT: &str = "SlideShow";

/// The words on the screen after the last slide, as PowerPoint's.
pub(super) const ENDED: &str = "放映结束，单击鼠标退出。";

/// How long the pointer stays still before it is hidden, as in PowerPoint.
pub(super) const HIDE_POINTER_AFTER: Duration = Duration::from_secs(3);

/// Where a show is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// The slide at this place of the presentation.
    Slide(usize),
    /// The black screen after the last slide.
    End,
}

/// The way a show goes through the slides: in order, leaving out the hidden
/// ones, unless one is asked for by its number or the show starts on it.
#[derive(Clone, Debug)]
pub(super) struct Run {
    hidden: Vec<bool>,
    pub(super) at: Place,
    /// The slide shown last, which the window shows once the show ends.
    pub(super) last_shown: usize,
}

impl Run {
    /// A show of slides, `hidden` saying which are left out, starting on
    /// the slide at `from`, or from the beginning.
    pub(super) fn new(hidden: Vec<bool>, from: Option<usize>) -> Self {
        let mut run = Run {
            hidden,
            at: Place::End,
            last_shown: from.unwrap_or(0),
        };
        match from {
            Some(index) if index < run.hidden.len() => run.go(Place::Slide(index)),
            _ => run.first(),
        }
        run
    }

    fn shown(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        (0..self.hidden.len()).filter(|index| !self.hidden[*index])
    }

    fn go(&mut self, place: Place) {
        if let Place::Slide(index) = place {
            self.last_shown = index;
        }
        self.at = place;
    }

    /// On to the next slide shown, or the end; `false` once past the end,
    /// when the show is over.
    pub(super) fn next(&mut self) -> bool {
        match self.at {
            Place::Slide(index) => {
                let next = self.shown().find(|each| *each > index);
                self.go(next.map_or(Place::End, Place::Slide));
                true
            }
            Place::End => false,
        }
    }

    /// The slide the show goes on to from here, if any.
    pub(super) fn peek_next(&self) -> Option<usize> {
        match self.at {
            Place::Slide(index) => self.shown().find(|each| *each > index),
            Place::End => None,
        }
    }

    /// Back to the slide shown before, staying on the first.
    pub(super) fn previous(&mut self) {
        let before = match self.at {
            Place::Slide(index) => self.shown().rev().find(|each| *each < index),
            Place::End => self.shown().next_back().or(Some(self.last_shown)),
        };
        if let Some(index) = before {
            self.go(Place::Slide(index));
        }
    }

    pub(super) fn first(&mut self) {
        let first = self.shown().next();
        self.go(first.map_or(Place::End, Place::Slide));
    }

    pub(super) fn last(&mut self) {
        let last = self.shown().next_back();
        self.go(last.map_or(Place::End, Place::Slide));
    }

    /// To the slide numbered `number`, counted from one, hidden or not.
    pub(super) fn go_to(&mut self, number: usize) {
        if (1..=self.hidden.len()).contains(&number) {
            self.go(Place::Slide(number - 1));
        }
    }
}

/// The screen blacked or whited out, with B or W.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Blank {
    Black,
    White,
}

/// The slide's bounds filling `bounds` as far as its shape lets it, in the
/// middle: black bars above and below, or at the sides.
pub(super) fn fitted(bounds: Bounds<Pixels>, (width, height): (f32, f32)) -> Bounds<Pixels> {
    let (room_w, room_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if width <= 0.0 || height <= 0.0 || room_w <= 0.0 || room_h <= 0.0 {
        return bounds;
    }
    let scale = (room_w / width).min(room_h / height);
    let (w, h) = (width * scale, height * scale);
    Bounds::new(
        point(
            bounds.origin.x + px((room_w - w) / 2.0),
            bounds.origin.y + px((room_h - h) / 2.0),
        ),
        size(px(w), px(h)),
    )
}

/// A transition being played: from the slide shown before, or black at
/// the start, to the slide shown now.
#[derive(Clone, Copy, Debug)]
pub(super) struct Playing {
    pub(super) from: Option<usize>,
    pub(super) effect: Effect,
    started: Instant,
    seconds: f32,
}

impl Playing {
    /// How far it has got, from 0 to 1.
    fn progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started);
        (elapsed.as_secs_f32() / self.seconds.max(0.01)).clamp(0.0, 1.0)
    }
}

/// Slides drawn as pictures before a transition needs them: the one shown,
/// which the next transition leaves, and the one the show goes on to.
#[derive(Default)]
pub(super) struct Pages {
    /// The size the screen shows a slide at, and the dots to a pixel, that
    /// they are drawn for.
    size: Option<(Size<Pixels>, f32)>,
    pub(super) drawn: HashMap<usize, SlideImage>,
    drawing: HashMap<usize, Task<()>>,
}

/// The show's window.
pub(super) struct SlideShow {
    owner: WeakEntity<PresentationWindow>,
    owner_window: AnyWindowHandle,
    pub(super) presentation: Rc<Presentation>,
    pub(super) fonts: Rc<FontBook>,
    pub(super) pictures: Rc<SlidePictures>,
    pub(super) run: Run,
    pub(super) blank: Option<Blank>,
    /// The number typed so far, for Enter to go to.
    typed: String,
    /// How far the wheel has turned, in lines.
    wheel: f32,
    /// Whether the pointer is over linked text, which shows the hand.
    over_link: bool,
    /// Where the slide was drawn last.
    pub(super) drawn: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    ended: bool,
    /// Hides the pointer once it has been still for a while.
    idle: Option<Task<()>>,
    pub(super) pointer_hidden: bool,
    /// The transition the slide shown is coming on with.
    pub(super) playing: Option<Playing>,
    /// Goes on by itself when the slide shown is set to.
    advancing: Option<Task<()>>,
    pub(super) pages: Pages,
    pub(super) step: usize,
    clips: Vec<tempfile::NamedTempFile>,
    /// The presenter's window, which closes with the show.
    pub(super) presenter: Option<AnyWindowHandle>,
}

impl SlideShow {
    /// Whether a key or click first brings the slide back from a black or
    /// white screen, as in PowerPoint, rather than going on.
    fn unblank(&mut self, cx: &mut Context<Self>) -> bool {
        self.typed.clear();
        if self.blank.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn next(&mut self, _: &ShowNext, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(number) = self.typed.parse::<usize>() {
            self.typed.clear();
            self.blank = None;
            let before = self.run.at;
            self.run.go_to(number);
            self.arrived(before, true, window, cx);
            return;
        }
        self.forward(window, cx);
    }

    fn forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unblank(cx) {
            return;
        }
        let before = self.run.at;
        if let Place::Slide(index) = before
            && self.step < self.presentation.slides()[index].steps()
        {
            self.step += 1;
            self.arrived(before, true, window, cx);
            if let Some(effect) = self.presentation.slides()[index]
                .entrance
                .and_then(|e| e.effect())
            {
                self.playing = Some(Playing {
                    from: Some(index),
                    effect,
                    started: cx.background_executor().now(),
                    seconds: f32::from(self.presentation.slides()[index].timeline.duration())
                        / 1000.,
                });
            }
            return;
        }
        if self.run.next() {
            self.arrived(before, true, window, cx);
        } else {
            self.end(window, cx);
        }
    }

    pub(super) fn previous(
        &mut self,
        _: &ShowPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.unblank(cx) {
            let before = self.run.at;
            if self.step > 0 {
                self.step -= 1;
            } else {
                self.run.previous();
            }
            self.arrived(before, false, window, cx);
        }
    }

    pub(super) fn first(&mut self, _: &ShowFirst, window: &mut Window, cx: &mut Context<Self>) {
        self.unblank(cx);
        let before = self.run.at;
        self.run.first();
        self.arrived(before, false, window, cx);
    }

    pub(super) fn last(&mut self, _: &ShowLast, window: &mut Window, cx: &mut Context<Self>) {
        self.unblank(cx);
        let before = self.run.at;
        self.run.last();
        self.arrived(before, false, window, cx);
    }

    /// After the show moved from `before`: the slide it is on now comes on
    /// with its transition when the show went forward to it, and goes on by
    /// itself when it is set to. `before` is `None` at the start of the
    /// show, which comes out of black.
    pub(super) fn arrived(
        &mut self,
        before: impl Into<Option<Place>>,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = before.into();
        if before != Some(self.run.at) {
            self.step = 0;
        }
        self.advancing = None;
        self.playing = None;
        let Place::Slide(index) = self.run.at else {
            cx.notify();
            return;
        };
        let Some(slide) = self.presentation.slides().get(index) else {
            return;
        };
        let moved = before != Some(self.run.at);
        if !forward && moved {
            self.step = slide.steps();
        }
        if forward
            && moved
            && let Some(transition) = slide.transition
        {
            let seconds = match transition.effect {
                // A moment of black, however short the cut is set to be.
                Effect::Cut {
                    through_black: true,
                } => transition.seconds.max(0.4),
                _ => transition.seconds,
            };
            self.playing = Some(Playing {
                from: match before {
                    Some(Place::Slide(from)) => Some(from),
                    _ => None,
                },
                effect: transition.effect,
                started: cx.background_executor().now(),
                seconds,
            });
        }
        if let Some(after) = slide.advance.after {
            let wait = after + self.playing.map_or(0.0, |playing| playing.seconds);
            let place = self.run.at;
            self.advancing = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs_f32(wait.max(0.0)))
                    .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.run.at == place && this.blank.is_none() && !this.ended {
                        this.forward(window, cx);
                    }
                });
            }));
        }
        cx.notify();
    }

    /// Draws the pictures of the slide shown and of the one after it, for
    /// slides `size` large on the screen, if they are not drawn yet. Each
    /// is taken down here and drawn on another thread. Others go, but for
    /// the one a transition playing comes from.
    fn draw_ahead(&mut self, size: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let size = (size, window.scale_factor());
        if self.pages.size != Some(size) {
            self.pages = Pages {
                size: Some(size),
                ..Pages::default()
            };
        }
        let Place::Slide(index) = self.run.at else {
            return;
        };
        let from = self.playing.and_then(|playing| playing.from);
        let wanted = [Some(index), self.run.peek_next(), from];
        let wanted = wanted.into_iter().flatten().collect::<Vec<_>>();
        self.pages.drawn.retain(|at, _| wanted.contains(at));
        self.pages.drawing.retain(|at, _| wanted.contains(at));
        for at in wanted {
            if self.pages.drawn.contains_key(&at) || self.pages.drawing.contains_key(&at) {
                continue;
            }
            let Some(drawing) = SlideDrawing::new(
                &self.presentation,
                at,
                size,
                &self.fonts,
                &self.pictures,
                window.text_system(),
                cx.svg_renderer(),
            ) else {
                continue;
            };
            let task = cx.spawn(async move |this, cx| {
                let page = cx
                    .background_executor()
                    .spawn(async move { drawing.draw() })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(page) = page
                        && this.pages.size == Some(size)
                    {
                        this.pages.drawn.insert(at, page);
                        if this.playing.is_some() {
                            cx.notify();
                        }
                    }
                });
            });
            self.pages.drawing.insert(at, task);
        }
    }

    /// Whether a click on the slide shown goes on: not when the slide is
    /// set to go on only by the keyboard or by itself.
    fn click_goes_on(&self) -> bool {
        match (self.run.at, self.blank) {
            (Place::Slide(index), None) => self
                .presentation
                .slides()
                .get(index)
                .is_none_or(|slide| slide.advance.on_click),
            _ => true,
        }
    }

    pub(super) fn toggle(&mut self, blank: Blank, cx: &mut Context<Self>) {
        self.typed.clear();
        self.blank = if self.blank == Some(blank) {
            None
        } else {
            Some(blank)
        };
        cx.notify();
    }

    fn black(&mut self, _: &ShowBlack, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle(Blank::Black, cx);
    }

    fn white(&mut self, _: &ShowWhite, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle(Blank::White, cx);
    }

    fn end_show(&mut self, _: &EndShow, window: &mut Window, cx: &mut Context<Self>) {
        self.end(window, cx);
    }

    /// Ends the show: the presentation's window shows the slide shown last
    /// and comes to the front.
    pub(super) fn end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ended {
            return;
        }
        self.ended = true;
        if let Some(presenter) = self.presenter.take() {
            // Later: the presenter view may be what asked the show to end.
            cx.defer(move |cx| {
                let _ = presenter.update(cx, |_, window, _| window.remove_window());
            });
        }
        let last = self.run.last_shown;
        let owner = self.owner.clone();
        let _ = self.owner_window.update(cx, |_, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.show_slide(last, cx);
                let focus = this.focus.clone();
                window.focus(&focus, cx);
            });
            window.activate_window();
        });
        window.remove_window();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, _: &mut Context<Self>) {
        self.take_digit(event);
    }

    /// Digits typed make the number Enter goes to.
    pub(super) fn take_digit(&mut self, event: &KeyDownEvent) {
        let keystroke = &event.keystroke;
        let plain = !keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.platform;
        let digit = keystroke.key.len() == 1 && keystroke.key.as_bytes()[0].is_ascii_digit();
        if plain && digit && self.typed.len() < 4 {
            self.typed.push_str(&keystroke.key);
        }
    }

    /// The link under a point of the window, on the slide shown.
    fn link_under(&self, position: Point<Pixels>, window: &Window) -> Option<String> {
        let (Place::Slide(index), None) = (self.run.at, self.blank) else {
            return None;
        };
        let drawn = self.drawn.get();
        let width = f32::from(drawn.size.width);
        if width <= 0.0 || !drawn.contains(&position) {
            return None;
        }
        let (points, _) = slide_points(&self.presentation);
        let per_pixel = points / width;
        let at = (
            f32::from(position.x - drawn.origin.x) * per_pixel,
            f32::from(position.y - drawn.origin.y) * per_pixel,
        );
        link_at_step(
            &self.presentation,
            index,
            at,
            &self.fonts,
            window,
            self.step,
        )
        .filter(|address| kernova_editor::links::opens(address))
    }

    fn click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let (Place::Slide(index), None) = (self.run.at, self.blank) {
            let drawn = self.drawn.get();
            let width = f32::from(drawn.size.width);
            if width > 0. && drawn.contains(&event.position) {
                let scale = 12700. * slide_points(&self.presentation).0 / width;
                let x = (f32::from(event.position.x - drawn.origin.x) * scale) as i64;
                let y = (f32::from(event.position.y - drawn.origin.y) * scale) as i64;
                if let Some((_, _, data)) = self.presentation.slides()[index]
                    .visible_at(self.step)
                    .rev()
                    .find(|s| {
                        let f = s.frame;
                        (f.x..=f.x + f.width).contains(&x) && (f.y..=f.y + f.height).contains(&y)
                    })
                    .and_then(|s| s.clip())
                {
                    let confirm = window.prompt(
                        PromptLevel::Info,
                        "使用系统播放器打开嵌入的媒体？",
                        Some("请仅播放可信文件中的音视频。"),
                        &["播放", "取消"],
                        cx,
                    );
                    cx.spawn_in(window, async move |this, cx| {
                        if !matches!(confirm.await, Ok(0)) {
                            return;
                        }
                        let result = cx
                            .background_spawn(async move { super::advanced::play(&data) })
                            .await;
                        let _ = this.update_in(cx, |this, w, cx| match result {
                            Ok(file) => this.clips.push(file),
                            Err(e) => {
                                let _response = w.prompt(
                                    PromptLevel::Warning,
                                    "无法播放媒体",
                                    Some(&e.to_string()),
                                    &["确定"],
                                    cx,
                                );
                            }
                        });
                    })
                    .detach();
                    return;
                }
            }
        }
        if let Some(address) = self.link_under(event.position, window) {
            cx.open_url(&address);
            return;
        }
        if self.click_goes_on() {
            self.forward(window, cx);
        }
    }

    /// Hides the pointer once it has been still for [`HIDE_POINTER_AFTER`];
    /// the system shows it again when it moves.
    pub(super) fn wait_to_hide_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.idle = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HIDE_POINTER_AFTER).await;
            if this
                .update(cx, |this, _| this.pointer_hidden = true)
                .is_err()
            {
                return;
            }
            // GPUI hides the pointer until it moves only when a key is
            // typed, so a key no part of Kernova takes is typed here: one
            // that produces no character, which nothing reads.
            let _ = cx.update(|window, cx| {
                window.dispatch_keystroke(
                    Keystroke {
                        modifiers: Modifiers::default(),
                        key: "f24".into(),
                        key_char: Some(String::new()),
                    },
                    cx,
                )
            });
        }));
    }

    fn moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = false;
        self.wait_to_hide_pointer(window, cx);
        let over = self.link_under(event.position, window).is_some();
        if over != self.over_link {
            self.over_link = over;
            cx.notify();
        }
    }

    /// The wheel pages, a notch at a time, as in PowerPoint.
    fn scrolled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => f32::from(delta.y) / 40.0,
            ScrollDelta::Pages(delta) => delta.y * 3.0,
        };
        self.wheel += lines;
        if self.wheel <= -1.0 {
            self.wheel = 0.0;
            self.forward(window, cx);
        } else if self.wheel >= 1.0 {
            self.wheel = 0.0;
            self.previous(&ShowPrevious, window, cx);
        }
    }
}

impl Render for SlideShow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Sample the slide timer once for both the completion check and drawing.
        let now = cx.background_executor().now();
        if self
            .playing
            .is_some_and(|playing| playing.progress(now) >= 1.0)
        {
            self.playing = None;
        }
        let playing = match (self.blank, self.run.at, self.playing) {
            (None, Place::Slide(index), Some(playing)) => Some((index, playing)),
            _ => None,
        };
        let screen: AnyElement = match (self.blank, self.run.at) {
            _ if playing.is_some() => {
                let (index, playing) = playing.expect("checked above");
                window.request_animation_frame();
                let viewport = window.viewport_size();
                let slide = fitted(
                    Bounds::new(Point::default(), viewport),
                    slide_points(&self.presentation),
                );
                self.draw_ahead(slide.size, window, cx);
                // A page as its picture where it is drawn, else drawn live.
                let pages = &self.pages.drawn;
                let previous = if playing.from == Some(index) {
                    Some(usize::MAX)
                } else {
                    playing.from
                };
                let layer = |at: usize| {
                    let (at, step) = if at == usize::MAX {
                        (index, self.step.saturating_sub(1))
                    } else if at == index {
                        (at, self.step)
                    } else {
                        (at, usize::MAX)
                    };
                    if let Some(page) = pages.get(&at)
                        && step >= self.presentation.slides()[at].steps()
                    {
                        return img(page.image.clone()).size_full().into_any_element();
                    }
                    let (presentation, fonts, pictures) = (
                        self.presentation.clone(),
                        self.fonts.clone(),
                        self.pictures.clone(),
                    );
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            paint_slide_with(
                                &presentation,
                                at,
                                bounds,
                                &fonts,
                                &pictures,
                                SlideOptions {
                                    step: Some(step),
                                    ..Default::default()
                                },
                                window,
                                cx,
                            );
                        },
                    )
                    .size_full()
                    .into_any_element()
                };
                transition_screen(
                    playing.effect,
                    playing.progress(now),
                    slide,
                    previous,
                    index,
                    &layer,
                )
            }
            (Some(Blank::Black), _) => div().into_any_element(),
            (Some(Blank::White), _) => div().size_full().bg(gpui_kit::white()).into_any_element(),
            (None, Place::End) => div()
                .id("show-ended")
                .w_full()
                .pt_6()
                .flex()
                .justify_center()
                .text_color(gpui_kit::white().opacity(0.85))
                .child(ENDED)
                .test_support()
                .into_any_element(),
            (None, Place::Slide(index)) => {
                let viewport = window.viewport_size();
                let slide = fitted(
                    Bounds::new(Point::default(), viewport),
                    slide_points(&self.presentation),
                );
                self.draw_ahead(slide.size, window, cx);
                let step = self.step;
                let (presentation, fonts, pictures, drawn) = (
                    self.presentation.clone(),
                    self.fonts.clone(),
                    self.pictures.clone(),
                    self.drawn.clone(),
                );
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let slide = fitted(bounds, slide_points(&presentation));
                        drawn.set(slide);
                        paint_slide_with(
                            &presentation,
                            index,
                            slide,
                            &fonts,
                            &pictures,
                            SlideOptions {
                                step: Some(step),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    },
                )
                .size_full()
                .into_any_element()
            }
        };
        div()
            .id("slide-show")
            .key_context(SHOW_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(gpui_kit::black())
            .when(self.over_link, |show| {
                show.cursor(CursorStyle::PointingHand)
            })
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::black))
            .on_action(cx.listener(Self::white))
            .on_action(cx.listener(Self::end_show))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .on_mouse_move(cx.listener(Self::moved))
            .on_scroll(cx.listener(Self::scrolled))
            .child(screen)
    }
}

/// Smoothly from 0 to 1, slow at both ends, as PowerPoint's transitions
/// move.
fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn way_of(side: Side) -> Way {
    side.into()
}

/// The screen while a transition plays, `t` of the way through: the old
/// slide (`None` for black) and the new one, each drawn by `layer`, moved,
/// clipped or faded over the place on the screen the slide takes.
///
/// This is the one place a transition is drawn: given the two pages and
/// how far it has got, it draws. A page is its picture once it is drawn
/// (see [`Pages`]), so it moves and fades as one, as PowerPoint's do; the
/// first slide of a show, and one gone to before its picture is ready,
/// are drawn live, which fades each shape on its own. Effects that bend or
/// break a page up (立方体, 翻页, 溶解) can paint strips of those pictures
/// behind this same call.
fn transition_screen(
    effect: Effect,
    t: f32,
    slide: Bounds<Pixels>,
    old: Option<usize>,
    new: usize,
    layer: &dyn Fn(usize) -> AnyElement,
) -> AnyElement {
    let mut old = old.map(layer);
    let new_layer = || layer(new);
    let (w, h) = (f32::from(slide.size.width), f32::from(slide.size.height));
    let e = ease(t);
    // A slide at an offset from its place.
    let placed = |element: AnyElement, dx: f32, dy: f32| {
        div()
            .absolute()
            .left(px(dx))
            .top(px(dy))
            .w(px(w))
            .h(px(h))
            .child(element)
            .into_any_element()
    };
    // The part (x, y, width, height) of a slide at its place.
    let clipped = |element: AnyElement, (x, y, cw, ch): (f32, f32, f32, f32)| {
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(cw.max(0.0)))
            .h(px(ch.max(0.0)))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left(px(-x))
                    .top(px(-y))
                    .w(px(w))
                    .h(px(h))
                    .child(element),
            )
            .into_any_element()
    };
    let faded = |element: AnyElement, opacity: f32| {
        div()
            .absolute()
            .size_full()
            .opacity(opacity.clamp(0.0, 1.0))
            .child(element)
            .into_any_element()
    };
    let white = |opacity: f32| {
        div()
            .absolute()
            .size_full()
            .bg(gpui_kit::white().opacity(opacity.clamp(0.0, 1.0)))
            .into_any_element()
    };
    let mut layers: Vec<AnyElement> = Vec::new();
    let mut keep_old = |layers: &mut Vec<AnyElement>| {
        if let Some(old) = old.take() {
            layers.push(placed(old, 0.0, 0.0));
        }
    };
    match effect {
        Effect::Cut { through_black } => {
            if !through_black || t >= 1.0 {
                layers.push(placed(new_layer(), 0.0, 0.0));
            }
        }
        Effect::Fade {
            through_black: false,
        } => {
            keep_old(&mut layers);
            layers.push(faded(new_layer(), t));
        }
        Effect::Fade {
            through_black: true,
        } => {
            if t < 0.5 {
                if let Some(old) = old.take() {
                    layers.push(faded(old, 1.0 - 2.0 * t));
                }
            } else {
                layers.push(faded(new_layer(), 2.0 * t - 1.0));
            }
        }
        Effect::Push { from } => {
            let (vx, vy) = way_of(from).vector();
            if let Some(old) = old.take() {
                layers.push(placed(old, -vx * e * w, -vy * e * h));
            }
            layers.push(placed(new_layer(), vx * (1.0 - e) * w, vy * (1.0 - e) * h));
        }
        Effect::Wipe { from } => {
            keep_old(&mut layers);
            let part = match from {
                Side::Right => (w * (1.0 - e), 0.0, w * e, h),
                Side::Left => (0.0, 0.0, w * e, h),
                Side::Top => (0.0, 0.0, w, h * e),
                Side::Bottom => (0.0, h * (1.0 - e), w, h * e),
            };
            layers.push(clipped(new_layer(), part));
        }
        Effect::Split { vertical, outward } => {
            keep_old(&mut layers);
            let (size, across) = if vertical { (w, true) } else { (h, false) };
            let part = |from: f32, length: f32| match across {
                true => (from, 0.0, length, h),
                false => (0.0, from, w, length),
            };
            if outward {
                layers.push(clipped(new_layer(), part(size / 2.0 * (1.0 - e), size * e)));
            } else {
                // From both edges in: the new slide drawn twice, a part from
                // each edge.
                let half = size / 2.0 * e;
                layers.push(clipped(new_layer(), part(0.0, half)));
                layers.push(clipped(new_layer(), part(size - half, half)));
            }
        }
        Effect::Uncover { to } => {
            let (vx, vy) = to.vector();
            layers.push(placed(new_layer(), 0.0, 0.0));
            if let Some(old) = old.take() {
                layers.push(placed(old, vx * e * w, vy * e * h));
            }
        }
        Effect::Cover { from } => {
            let (vx, vy) = from.vector();
            keep_old(&mut layers);
            layers.push(placed(new_layer(), vx * (1.0 - e) * w, vy * (1.0 - e) * h));
        }
        Effect::Flash => {
            if t < 0.5 {
                keep_old(&mut layers);
                layers.push(white(2.0 * t));
            } else {
                layers.push(placed(new_layer(), 0.0, 0.0));
                layers.push(white(2.0 - 2.0 * t));
            }
        }
    }
    div()
        .id("show-transition")
        .absolute()
        .left(slide.origin.x)
        .top(slide.origin.y)
        .w(slide.size.width)
        .h(slide.size.height)
        .overflow_hidden()
        .children(layers)
        .test_support()
        .into_any_element()
}

impl PresentationWindow {
    pub(super) fn start_from_beginning(
        &mut self,
        _: &StartFromBeginning,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_show(None, window, cx);
    }

    pub(super) fn start_from_current(
        &mut self,
        _: &StartFromCurrent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_show(Some(self.current), window, cx);
    }

    /// Alt+F5: from the beginning, with 演示者视图 even on one screen.
    pub(super) fn start_presenter_view(
        &mut self,
        _: &StartPresenterView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_show_with(None, true, window, cx);
    }

    /// Opens the show, full screen on the display this window is on, from
    /// the slide at `from` or from the beginning; with two screens and
    /// 使用演示者视图, the show goes on the other one and 演示者视图 on
    /// this one.
    pub(super) fn start_show(
        &mut self,
        from: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_show_with(from, false, window, cx);
    }

    /// Opens the show, with 演示者视图 when `presenter` says so or two
    /// screens and 使用演示者视图 call for it.
    pub(super) fn start_show_with(
        &mut self,
        from: Option<usize>,
        presenter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slide_count() == 0 {
            return;
        }
        let here = window.display(cx);
        let other = here.as_ref().and_then(|here| {
            cx.displays()
                .into_iter()
                .find(|display| display.id() != here.id())
        });
        let presenter = presenter || (self.use_presenter_view && other.is_some());
        let presenter_display = here.clone();
        let hidden = self
            .presentation
            .slides()
            .iter()
            .map(|slide| slide.hidden)
            .collect();
        let run = Run::new(hidden, from);
        // With 演示者视图, the audience's screen is the other one.
        let display = if presenter { other.or(here) } else { here };
        let bounds = display
            .as_ref()
            .map_or_else(|| window.bounds(), |display| display.bounds());
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Fullscreen(bounds)),
            display_id: display.map(|display| display.id()),
            titlebar: None,
            app_id: Some("kernova".into()),
            ..Default::default()
        };
        let owner = cx.entity().downgrade();
        let owner_window = window.window_handle();
        let (presentation, fonts, pictures) = (
            self.presentation.clone(),
            self.fonts.clone(),
            self.pictures.clone(),
        );
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                SlideShow {
                    owner,
                    owner_window,
                    presentation,
                    fonts,
                    pictures,
                    run,
                    blank: None,
                    typed: String::new(),
                    wheel: 0.0,
                    over_link: false,
                    drawn: Rc::new(Cell::new(Bounds::default())),
                    focus,
                    ended: false,
                    idle: None,
                    pointer_hidden: false,
                    playing: None,
                    advancing: None,
                    pages: Pages::default(),
                    step: 0,
                    clips: vec![],
                    presenter: None,
                }
            })
        });
        let presenter_options = presenter.then(|| {
            let bounds = presenter_display
                .as_ref()
                .map_or_else(|| window.bounds(), |display| display.bounds());
            WindowOptions {
                window_bounds: Some(WindowBounds::Fullscreen(bounds)),
                display_id: presenter_display.as_ref().map(|display| display.id()),
                app_id: Some("kernova".into()),
                ..Default::default()
            }
        });
        // Windows and macOS open it full screen; on Linux the window
        // manager is asked to once it is there.
        cx.spawn(async move |_, cx| {
            let Ok((shown, show)) = opened.await else {
                return;
            };
            let _ = shown.update(cx, |_, window, cx| {
                if !window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                show.update(cx, |show, cx| {
                    show.wait_to_hide_pointer(window, cx);
                    // The first slide comes on out of black.
                    show.arrived(None, true, window, cx);
                });
            });
            let Some(options) = presenter_options else {
                return;
            };
            let entity = show.clone();
            let opening = cx.update(|cx| {
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| super::presenter::PresenterView::new(entity, shown, window, cx))
                })
            });
            let Ok((presenter, _)) = opening.await else {
                return;
            };
            show.update(cx, |show, _| show.presenter = Some(presenter));
            let _ = presenter.update(cx, |_, window, _| {
                if !window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                window.activate_window();
            });
        })
        .detach();
    }

    /// 幻灯片放映's groups: 开始放映幻灯片 and 设置.
    pub(super) fn show_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let any = self.slide_count() > 0;
        let from_start = RibbonButton::new("show-from-beginning", IconName::Play, "从头开始")
            .tooltip("从头开始 (F5)")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_from_beginning(&StartFromBeginning, window, cx)
            }));
        let from_current =
            RibbonButton::new(
                "show-from-current",
                IconName::MonitorPlay,
                "从当前幻灯片开始",
            )
            .tooltip("从当前幻灯片开始 (Shift+F5)")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_from_current(&StartFromCurrent, window, cx)
            }));
        let presenter = RibbonButton::new("show-presenter", IconName::Presentation, "演示者视图")
            .tooltip("在演示者视图中从头开始 (Alt+F5)")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_presenter_view(&StartPresenterView, window, cx)
            }));
        let hide = RibbonButton::new("show-hide-slide", IconName::EyeOff, "隐藏幻灯片")
            .tooltip("隐藏幻灯片：放映时跳过所选幻灯片")
            .disabled(!any)
            .selected(self.chosen_hidden(cx))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_hidden(window, cx)));
        vec![
            RibbonGroup::new("show-start", "开始放映幻灯片")
                .icon(IconName::Play)
                .fold_order(2)
                .child(from_start)
                .child(from_current),
            RibbonGroup::new("show-setup", "设置")
                .icon(IconName::EyeOff)
                .fold_order(1)
                .child(hide),
            RibbonGroup::new("show-monitors", "监视器")
                .icon(IconName::Presentation)
                .fold_order(0)
                .child(presenter)
                .child(
                    neo_ui::ribbon::ribbon_rows().child(
                        neo_ui::Checkbox::new("show-use-presenter")
                            .label("使用演示者视图")
                            .checked(self.use_presenter_view)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.use_presenter_view = *on;
                                cx.notify();
                            })),
                    ),
                ),
        ]
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(super::CONTEXT);
    let show = Some(SHOW_CONTEXT);
    if cfg!(target_os = "macos") {
        // PowerPoint for Mac's own, beside F5.
        cx.bind_keys([
            KeyBinding::new("cmd-shift-enter", StartFromBeginning, context),
            KeyBinding::new("cmd-enter", StartFromCurrent, context),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("f5", StartFromBeginning, context),
        KeyBinding::new("shift-f5", StartFromCurrent, context),
        KeyBinding::new("alt-f5", StartPresenterView, context),
        KeyBinding::new("right", ShowNext, show),
        KeyBinding::new("down", ShowNext, show),
        KeyBinding::new("space", ShowNext, show),
        KeyBinding::new("enter", ShowNext, show),
        KeyBinding::new("pagedown", ShowNext, show),
        KeyBinding::new("n", ShowNext, show),
        KeyBinding::new("left", ShowPrevious, show),
        KeyBinding::new("up", ShowPrevious, show),
        KeyBinding::new("backspace", ShowPrevious, show),
        KeyBinding::new("pageup", ShowPrevious, show),
        KeyBinding::new("p", ShowPrevious, show),
        KeyBinding::new("home", ShowFirst, show),
        KeyBinding::new("end", ShowLast, show),
        KeyBinding::new("b", ShowBlack, show),
        KeyBinding::new(".", ShowBlack, show),
        KeyBinding::new("w", ShowWhite, show),
        KeyBinding::new(",", ShowWhite, show),
        KeyBinding::new("escape", EndShow, show),
        KeyBinding::new("-", EndShow, show),
    ]);
    // 演示者视图 pages the show with the same keys.
    let presenter = Some(super::presenter::PRESENTER_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("right", ShowNext, presenter),
        KeyBinding::new("down", ShowNext, presenter),
        KeyBinding::new("space", ShowNext, presenter),
        KeyBinding::new("enter", ShowNext, presenter),
        KeyBinding::new("pagedown", ShowNext, presenter),
        KeyBinding::new("n", ShowNext, presenter),
        KeyBinding::new("left", ShowPrevious, presenter),
        KeyBinding::new("up", ShowPrevious, presenter),
        KeyBinding::new("backspace", ShowPrevious, presenter),
        KeyBinding::new("pageup", ShowPrevious, presenter),
        KeyBinding::new("p", ShowPrevious, presenter),
        KeyBinding::new("home", ShowFirst, presenter),
        KeyBinding::new("end", ShowLast, presenter),
        KeyBinding::new("b", ShowBlack, presenter),
        KeyBinding::new(".", ShowBlack, presenter),
        KeyBinding::new("w", ShowWhite, presenter),
        KeyBinding::new(",", ShowWhite, presenter),
        KeyBinding::new("escape", EndShow, presenter),
        KeyBinding::new("-", EndShow, presenter),
    ]);
}

#[cfg(test)]
mod tests {
    use super::{Place, Run, fitted};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn hidden_slides_are_left_out_unless_asked_for() {
        // Five slides, the second and the last hidden.
        let hidden = vec![false, true, false, false, true];
        let mut run = Run::new(hidden.clone(), None);
        assert_eq!(run.at, Place::Slide(0));
        assert!(run.next());
        assert_eq!(run.at, Place::Slide(2));
        run.next();
        assert_eq!(run.at, Place::Slide(3));
        run.next();
        assert_eq!(run.at, Place::End, "the hidden last slide is left out");
        assert!(!run.next(), "past the end the show is over");
        assert_eq!(run.last_shown, 3);
        run.previous();
        assert_eq!(run.at, Place::Slide(3));
        run.first();
        run.previous();
        assert_eq!(run.at, Place::Slide(0), "the first stays");
        // By its number, a hidden slide shows.
        run.go_to(2);
        assert_eq!(run.at, Place::Slide(1));
        run.go_to(9);
        assert_eq!(run.at, Place::Slide(1));
        // Starting on a hidden slide shows it, then goes on.
        let mut run = Run::new(hidden.clone(), Some(4));
        assert_eq!(run.at, Place::Slide(4));
        run.next();
        assert_eq!(run.at, Place::End);
        run.last();
        assert_eq!(run.at, Place::Slide(3));
        // Every slide hidden: straight to the end.
        let run = Run::new(vec![true, true], None);
        assert_eq!(run.at, Place::End);
    }

    #[test]
    fn the_slide_fills_the_screen_as_far_as_its_shape_lets_it() {
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        // 16:9 on a 16:9 screen: no bars.
        assert_eq!(fitted(screen, (960., 540.)), screen);
        // 4:3: bars at the sides.
        let four_three = fitted(screen, (720., 540.));
        assert_eq!(four_three.size, size(px(1440.), px(1080.)));
        assert_eq!(four_three.origin, point(px(240.), px(0.)));
        // Portrait A4-ish on the same screen: the height fills.
        let tall = fitted(screen, (540., 960.));
        assert_eq!(tall.size.height, px(1080.));
        assert_eq!(tall.origin.y, px(0.));
    }
}
