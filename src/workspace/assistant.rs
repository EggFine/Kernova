//! The AI assistant's sidebar at the right of the document: opening and
//! closing it, and how wide it is.

use super::{ToggleAssistant, Workspace};
use crate::assistant::{self, Assistant, Closed};
use gpui_kit::*;
use neo_ui::split::{Split, SplitAxis, SplitEvent, SplitPane, SplitState};

/// How wide the sidebar opens the first time, and how narrow and how wide it
/// may be made, in logical pixels.
const WIDTH: f32 = 360.;
const LEAST: f32 = 280.;
const MOST: f32 = 640.;
/// The least left to the document.
const DOCUMENT: f32 = 180.;

/// The sidebar and what lays it beside the document.
pub(super) struct Sidebar {
    /// Made when it is first opened, and kept with its conversation while
    /// it is closed.
    view: Option<Entity<Assistant>>,
    open: bool,
    split: Entity<SplitState>,
    _subscriptions: Vec<Subscription>,
}

impl Sidebar {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let width = assistant::width(cx).unwrap_or(WIDTH).clamp(LEAST, MOST);
        let split = cx.new(|_| {
            SplitState::new(SplitAxis::Horizontal)
                .pane(SplitPane::new().min(px(DOCUMENT)).grows())
                .pane(
                    SplitPane::new()
                        .size(px(width))
                        .min(px(LEAST))
                        .max(px(MOST)),
                )
        });
        let resized = cx.subscribe(&split, |_, split, event, cx| {
            if let SplitEvent::Resized { .. } = event
                && let Some(width) = split.read(cx).size(1)
            {
                assistant::set_width(f32::from(width), cx);
            }
        });
        Sidebar {
            view: None,
            open: false,
            split,
            _subscriptions: vec![resized],
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Another document took the place of the open one.
    pub(super) fn document_replaced(&self, cx: &mut App) {
        if let Some(view) = &self.view {
            view.update(cx, |view, cx| view.file_replaced(cx));
        }
    }

    /// `document` with the sidebar at its right, while that is open.
    pub(super) fn beside(&self, document: AnyElement) -> AnyElement {
        match &self.view {
            Some(view) if self.open => Split::new("assistant-split", &self.split)
                .pane(document)
                .named_pane("AI 助手", view.clone())
                .size_full()
                .into_any_element(),
            _ => document,
        }
    }
}

impl Workspace {
    /// Alt+I, and the button in the title bar: opens the sidebar and goes to
    /// it, or closes it and goes back to the document.
    pub(super) fn toggle_assistant(
        &mut self,
        _: &ToggleAssistant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.open {
            self.sidebar.open = false;
            self.focus_editor(window, cx);
        } else {
            self.open_assistant(window, cx);
        }
        cx.notify();
    }

    fn open_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // It is about the document, which 文件's backstage covers.
        self.backstage = None;
        if self.sidebar.view.is_none() {
            let view = assistant::for_document(self.editor.clone(), cx.weak_entity(), window, cx);
            let closed = cx.subscribe(&view, |this, _, _: &Closed, cx| {
                this.sidebar.open = false;
                cx.notify();
            });
            // What is selected and what can be taken back show in it.
            let shown = view.downgrade();
            let edited = cx.observe(&self.editor, move |_, _, cx| {
                let _ = shown.update(cx, |_, cx| cx.notify());
            });
            self.sidebar.view = Some(view);
            self.sidebar._subscriptions.extend([closed, edited]);
        }
        self.sidebar.open = true;
        if let Some(view) = &self.sidebar.view {
            view.update(cx, |view, cx| view.enter(window, cx));
        }
    }
}

#[cfg(test)]
impl Workspace {
    pub(crate) fn editor_and_assistant(
        &self,
    ) -> (Entity<kernova_editor::Editor>, Option<Entity<Assistant>>) {
        let view = self.sidebar.view.clone().filter(|_| self.sidebar.open);
        (self.editor.clone(), view)
    }
}
