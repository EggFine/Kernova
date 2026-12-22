//! The notes pane under the slide, as PowerPoint's: the speaker notes of
//! the slide shown, typed straight into the presentation. A burst of
//! typing is one step to undo. The status bar's 备注 shows and hides it.

use super::{EditKind, PresentationWindow};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use neo_ui::input::{InputEvent, TextareaState};

/// How tall the notes pane is.
const NOTES_HEIGHT: f32 = 92.;

pub(super) struct NotesPane {
    pub(super) input: Entity<TextareaState>,
    pub(super) shown: bool,
    /// The slide whose notes the input holds.
    pub(super) slide: Option<kernova_slides::SlideId>,
    /// Notes for the input to take when the window is next drawn.
    pub(super) pending: Option<String>,
}

impl NotesPane {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        NotesPane {
            input: cx.new(|cx| TextareaState::new(window, cx).placeholder("单击此处添加备注")),
            shown: true,
            slide: None,
            pending: None,
        }
    }
}

impl PresentationWindow {
    /// Puts the notes of the slide shown in the notes pane, when it shows
    /// another slide than before or its notes changed by an undo. The
    /// input takes them when the window is next drawn.
    pub(super) fn sync_notes(&mut self, cx: &mut Context<Self>) {
        let slide = self.presentation.slides().get(self.current);
        let (id, text) = match slide {
            Some(slide) => (Some(slide.id), slide.notes.clone()),
            None => (None, String::new()),
        };
        let held = self.notes.input.read(cx).value();
        if self.notes.slide == id && held.as_ref() == text && self.notes.pending.is_none() {
            return;
        }
        self.notes.slide = id;
        self.notes.pending = Some(text);
        cx.notify();
    }

    /// Hands the input the notes [`Self::sync_notes`] left for it.
    pub(super) fn take_pending_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.notes.pending.take() {
            self.notes
                .input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    pub(super) fn notes_event(
        &mut self,
        input: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let Some(slide) = self.notes.slide else {
            return;
        };
        let text = input.read(cx).value().to_string();
        if self.presentation.slide(slide).map(|s| s.notes.as_str()) == Some(text.as_str()) {
            return;
        }
        if let Err(error) = self.edit(EditKind::Notes(slide), window, cx, |tx| {
            tx.set_notes(slide, &text)
        }) {
            self.notify(neo_ui::Toast::error(error.to_string()), window, cx);
        }
    }

    pub(super) fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notes.shown = !self.notes.shown;
        if !self.notes.shown {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The notes pane, under the slide.
    pub(super) fn notes_pane(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.notes.shown || self.slide_count() == 0 {
            return None;
        }
        Some(
            div()
                .id("notes-pane")
                .flex_shrink_0()
                .h(px(NOTES_HEIGHT))
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .child(
                    neo_ui::Textarea::new(&self.notes.input)
                        .accessibility_label("备注")
                        .h_full()
                        .min_h_0(),
                )
                .test_support()
                .into_any_element(),
        )
    }
}
