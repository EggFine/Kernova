//! 演示者视图: what the speaker sees while the audience sees the show. The
//! slide shown, the next one, the notes, how long the show has run and the
//! time of day, and buttons for the show: back, on, black or white, end.
//! It drives the show's window, which keeps where the show is; the keys
//! that page the show page it here too.
//!
//! With two screens, 使用演示者视图 puts it on the presentation window's
//! screen and the show on the other, as PowerPoint does. With one, Alt+F5
//! opens it over the show, for rehearsing.

use super::show::{
    Blank, EndShow, Place, ShowBlack, ShowFirst, ShowLast, ShowNext, ShowPrevious, ShowWhite,
    SlideShow, fitted,
};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_editor::fonts::FontBook;
use kernova_editor::slide_view::{SlideOptions, SlidePictures, paint_slide_with, slide_points};
use kernova_slides::Presentation;
use neo_ui::Button;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub(super) const PRESENTER_CONTEXT: &str = "PresenterView";

/// The notes' type sizes 放大文字 and 缩小文字 step through.
const NOTE_SIZES: [f32; 9] = [12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 40.0];

/// The notes' size until one is chosen: large enough to read standing.
const NOTE_SIZE: f32 = 20.0;

/// Where in [`NOTE_SIZES`] a size is, or the nearest to it.
fn note_size_at(size: f32) -> usize {
    (0..NOTE_SIZES.len())
        .min_by(|a, b| {
            let off = |at: &usize| (NOTE_SIZES[*at] - size).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap_or(0)
}

/// The time a show has run, as the presenter's timer shows it: 0:01:23.
pub(super) fn timer_text(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The timer: running, or paused with what it had counted.
#[derive(Clone, Copy, Debug)]
pub(super) struct Timer {
    started: Instant,
    paused: Option<Instant>,
    /// Time spent paused, which does not count.
    stopped: Duration,
}

impl Timer {
    fn new() -> Self {
        Timer {
            started: Instant::now(),
            paused: None,
            stopped: Duration::ZERO,
        }
    }

    pub(super) fn elapsed(&self) -> Duration {
        let until = self.paused.unwrap_or_else(Instant::now);
        until
            .duration_since(self.started)
            .saturating_sub(self.stopped)
    }

    pub(super) fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    fn toggle(&mut self) {
        match self.paused.take() {
            Some(at) => self.stopped += at.elapsed(),
            None => self.paused = Some(Instant::now()),
        }
    }
}

/// The presenter's window.
pub(super) struct PresenterView {
    show: WeakEntity<SlideShow>,
    show_window: AnyWindowHandle,
    presentation: Rc<Presentation>,
    fonts: Rc<FontBook>,
    pictures: Rc<SlidePictures>,
    pub(super) timer: Timer,
    pub(super) note_size: usize,
    focus: FocusHandle,
    _ticking: Task<()>,
    _watching: Subscription,
}

impl PresenterView {
    pub(super) fn new(
        show: Entity<SlideShow>,
        show_window: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (presentation, fonts, pictures) = {
            let show = show.read(cx);
            (
                show.presentation.clone(),
                show.fonts.clone(),
                show.pictures.clone(),
            )
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The timer and the clock go on every second.
        let ticking = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let watching = cx.observe(&show, |_, _, cx| cx.notify());
        PresenterView {
            show: show.downgrade(),
            show_window,
            presentation,
            fonts,
            pictures,
            timer: Timer::new(),
            note_size: note_size_at(
                crate::state::current(cx)
                    .slides
                    .presenter_notes
                    .unwrap_or(NOTE_SIZE),
            ),
            focus,
            _ticking: ticking,
            _watching: watching,
        }
    }

    /// Runs `f` on the show, in the show's window.
    fn drive(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut SlideShow, &mut Window, &mut Context<SlideShow>),
    ) {
        let show = self.show.clone();
        let _ = self.show_window.update(cx, |_, window, cx| {
            let _ = show.update(cx, |show, cx| f(show, window, cx));
        });
    }

    fn next(&mut self, action: &ShowNext, _: &mut Window, cx: &mut Context<Self>) {
        let action = action.clone();
        self.drive(cx, move |show, window, cx| show.next(&action, window, cx));
    }

    fn previous(&mut self, action: &ShowPrevious, _: &mut Window, cx: &mut Context<Self>) {
        let action = action.clone();
        self.drive(cx, move |show, window, cx| {
            show.previous(&action, window, cx)
        });
    }

    fn first(&mut self, action: &ShowFirst, _: &mut Window, cx: &mut Context<Self>) {
        let action = action.clone();
        self.drive(cx, move |show, window, cx| show.first(&action, window, cx));
    }

    fn last(&mut self, action: &ShowLast, _: &mut Window, cx: &mut Context<Self>) {
        let action = action.clone();
        self.drive(cx, move |show, window, cx| show.last(&action, window, cx));
    }

    fn black(&mut self, _: &ShowBlack, _: &mut Window, cx: &mut Context<Self>) {
        self.drive(cx, |show, _, cx| show.toggle(Blank::Black, cx));
    }

    fn white(&mut self, _: &ShowWhite, _: &mut Window, cx: &mut Context<Self>) {
        self.drive(cx, |show, _, cx| show.toggle(Blank::White, cx));
    }

    fn end_show(&mut self, _: &EndShow, _: &mut Window, cx: &mut Context<Self>) {
        self.drive(cx, |show, window, cx| show.end(window, cx));
    }

    /// Digits and Enter go to a slide here as in the show.
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let event = event.clone();
        self.drive(cx, move |show, _, _| show.take_digit(&event));
    }

    /// Where the show is, and the slide after it, if any.
    fn places(&self, cx: &App) -> Option<(Place, Option<Blank>, Option<usize>, usize)> {
        let show = self.show.upgrade()?;
        let show = show.read(cx);
        Some((
            show.run.at,
            show.blank,
            show.run.peek_next(),
            show.run.last_shown,
        ))
    }

    /// Makes the notes a step larger or smaller, and keeps the size
    /// for the next show.
    fn resize_notes(&mut self, larger: bool, cx: &mut Context<Self>) {
        self.note_size = match larger {
            true => (self.note_size + 1).min(NOTE_SIZES.len() - 1),
            false => self.note_size.saturating_sub(1),
        };
        let size = NOTE_SIZES[self.note_size];
        crate::state::update(cx, |state| state.slides.presenter_notes = Some(size));
        cx.notify();
    }

    /// A slide filling `bounds` as far as its shape lets it, framed by a
    /// hairline just outside it so a white slide stands out from a light
    /// window.
    fn slide(&self, index: usize, step: usize, frame: Hsla) -> AnyElement {
        let (presentation, fonts, pictures) = (
            self.presentation.clone(),
            self.fonts.clone(),
            self.pictures.clone(),
        );
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let slide = fitted(bounds, slide_points(&presentation));
                window.paint_quad(fill(slide, gpui_kit::white()));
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
                window.paint_quad(outline(slide.dilate(px(1.)), frame, BorderStyle::Solid));
            },
        )
        .size_full()
        .into_any_element()
    }
}

impl Render for PresenterView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let Some((at, blank, next, last_shown)) = self.places(cx) else {
            return div().id("presenter-view").into_any_element();
        };
        let count = self.presentation.slides().len();
        let shown_number = match at {
            Place::Slide(index) => index + 1,
            Place::End => last_shown + 1,
        };
        let step = self.show.upgrade().map_or(0, |s| s.read(cx).step);
        let steps = match at {
            Place::Slide(i) => self.presentation.slides()[i].steps(),
            Place::End => 0,
        };
        let current: AnyElement = match (at, blank) {
            (_, Some(Blank::Black)) | (Place::End, _) => {
                div().size_full().bg(gpui_kit::black()).into_any_element()
            }
            (_, Some(Blank::White)) => div().size_full().bg(gpui_kit::white()).into_any_element(),
            (Place::Slide(index), None) => self.slide(index, step, border),
        };
        let upcoming: AnyElement = match (at, next) {
            (Place::Slide(index), _) if step < steps => self.slide(index, step + 1, border),
            (Place::Slide(_), Some(index)) => self.slide(index, 0, border),
            _ => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::black())
                .text_color(gpui_kit::white().opacity(0.85))
                .child("放映结束")
                .into_any_element(),
        };
        let notes = match at {
            Place::Slide(index) => self
                .presentation
                .slides()
                .get(index)
                .map(|slide| slide.notes.clone())
                .unwrap_or_default(),
            Place::End => String::new(),
        };
        let paused = self.timer.is_paused();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .id("presenter-timer")
                    .text_xl()
                    .child(timer_text(self.timer.elapsed())),
            )
            .child(
                Button::new("presenter-pause")
                    .ghost()
                    .compact()
                    .icon(if paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    })
                    .tooltip(if paused {
                        "继续计时"
                    } else {
                        "暂停计时"
                    })
                    .accessibility_label(if paused {
                        "继续计时"
                    } else {
                        "暂停计时"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.timer.toggle();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("presenter-restart")
                    .ghost()
                    .compact()
                    .icon(IconName::RotateCcw)
                    .tooltip("重新开始计时")
                    .accessibility_label("重新开始计时")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.timer = Timer::new();
                        cx.notify();
                    })),
            )
            .children((steps > 0).then(|| format!("对象 {step} / {steps}")))
            .child(div().flex_1())
            .child(
                div()
                    .text_color(muted)
                    .child(jiff::ZonedDateTime::now().strftime("%H:%M").to_string()),
            )
            .child(
                Button::new("presenter-end")
                    .outline()
                    .label("结束放映")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.end_show(&EndShow, window, cx)),
                    ),
            );
        let navigation = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_2()
            .py_2()
            .child(
                Button::new("presenter-previous")
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .tooltip("上一张")
                    .accessibility_label("上一张")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.previous(&ShowPrevious, window, cx)),
                    ),
            )
            .child(
                div()
                    .id("presenter-place")
                    .min_w(rems(7.))
                    .text_center()
                    .child(format!("幻灯片 {shown_number} / {count}")),
            )
            .child(
                Button::new("presenter-next")
                    .ghost()
                    .icon(IconName::ChevronRight)
                    .tooltip("下一张")
                    .accessibility_label("下一张")
                    .on_click(cx.listener(|this, _, window, cx| this.next(&ShowNext, window, cx))),
            )
            .child(div().w(rems(1.)))
            .child(
                Button::new("presenter-black")
                    .ghost()
                    .compact()
                    .icon(IconName::Moon)
                    .label("黑屏")
                    .selected(blank == Some(Blank::Black))
                    .tooltip("黑屏 (B)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.black(&ShowBlack, window, cx)),
                    ),
            );
        let size = NOTE_SIZES[self.note_size.min(NOTE_SIZES.len() - 1)];
        let notes_panel = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().text_sm().text_color(muted).child("备注"))
                    .child(
                        Button::new("presenter-notes-larger")
                            .ghost()
                            .xsmall()
                            .icon(IconName::AArrowUp)
                            .tooltip("放大文字")
                            .accessibility_label("放大文字")
                            .disabled(self.note_size + 1 >= NOTE_SIZES.len())
                            .on_click(cx.listener(|this, _, _, cx| this.resize_notes(true, cx))),
                    )
                    .child(
                        Button::new("presenter-notes-smaller")
                            .ghost()
                            .xsmall()
                            .icon(IconName::AArrowDown)
                            .tooltip("缩小文字")
                            .accessibility_label("缩小文字")
                            .disabled(self.note_size == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.resize_notes(false, cx))),
                    ),
            )
            .child(
                div()
                    .id("presenter-notes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .text_size(px(size))
                    .line_height(relative(1.5))
                    .child(if notes.trim().is_empty() {
                        div().text_color(muted).child("这张幻灯片没有备注。")
                    } else {
                        div().child(notes)
                    })
                    .test_support(),
            );
        div()
            .id("presenter-view")
            .key_context(PRESENTER_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::black))
            .on_action(cx.listener(Self::white))
            .on_action(cx.listener(Self::end_show))
            .on_key_down(cx.listener(Self::key_down))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .p_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_grow(0.62)
                            .flex_basis(relative(0.62))
                            .min_w_0()
                            .child(
                                div()
                                    .id("presenter-current")
                                    .flex_1()
                                    .min_h_0()
                                    .child(current),
                            )
                            .child(navigation),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_grow(0.38)
                            .flex_basis(relative(0.38))
                            .min_w_0()
                            .gap_3()
                            .child(div().text_sm().text_color(muted).child("下一张幻灯片"))
                            .child(
                                div()
                                    .id("presenter-next-slide")
                                    .h(rems(13.))
                                    .child(upcoming)
                                    .test_support(),
                            )
                            .child(notes_panel),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::timer_text;
    use std::time::Duration;

    #[test]
    fn the_timer_reads_hours_minutes_and_seconds() {
        assert_eq!(timer_text(Duration::from_secs(0)), "0:00:00");
        assert_eq!(timer_text(Duration::from_secs(83)), "0:01:23");
        assert_eq!(timer_text(Duration::from_secs(3_725)), "1:02:05");
    }
}
