//! The assistant's sidebar at the right of a window's file: opening and
//! closing it, and how wide it is. The same in every kind of window.

use super::surface::Surface;
use super::{Assistant, Closed, prefs};
use crate::file_window::FileWindow;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use neo_ui::Button;
use neo_ui::split::{Split, SplitAxis, SplitEvent, SplitPane, SplitState};

actions!(kernova_assistant, [ToggleAssistant]);

/// Alt+I in a window's key context, or Cmd+Option+I on macOS, where Option
/// types characters.
pub(crate) fn bind_keys(context: &'static str, cx: &mut App) {
    let key = if cfg!(target_os = "macos") {
        "cmd-alt-i"
    } else {
        "alt-i"
    };
    cx.bind_keys([KeyBinding::new(key, ToggleAssistant, Some(context))]);
}

/// How wide the sidebar opens the first time, and how narrow and how wide it
/// may be made, in logical pixels.
const WIDTH: f32 = 360.;
const LEAST: f32 = 280.;
const MOST: f32 = 640.;
/// The least left to the file.
const FILE: f32 = 180.;

/// The sidebar and what lays it beside the file.
pub(crate) struct Sidebar {
    /// Made when it is first opened, and kept with its conversation while
    /// it is closed.
    view: Option<Entity<Assistant>>,
    /// Its own, to know when it has the focus.
    focus: Option<FocusHandle>,
    open: bool,
    split: Entity<SplitState>,
    _subscriptions: Vec<Subscription>,
}

/// A window with the sidebar.
pub(crate) trait SidebarHost: FileWindow {
    fn sidebar(&mut self) -> &mut Sidebar;

    /// What the assistant needs of the window's file.
    fn surface(&self, cx: &mut Context<Self>) -> Box<dyn Surface>;

    /// Closes what covers the file, as 文件's backstage does.
    fn uncover_file(&mut self);

    /// Tells the sidebar when the file or what is selected in it changes:
    /// it shows both.
    fn tell(&self, sidebar: WeakEntity<Assistant>, cx: &mut Context<Self>) -> Subscription {
        cx.observe_self(move |_, cx| {
            let _ = sidebar.update(cx, |_, cx| cx.notify());
        })
    }

    /// Alt+I, and the button in the title bar: opens the sidebar and goes to
    /// it, or closes it and goes back to the file.
    fn toggle_assistant(
        &mut self,
        _: &ToggleAssistant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar().open {
            self.sidebar().open = false;
            self.focus_file(window, cx);
        } else {
            self.uncover_file();
            let view = match self.sidebar().view.clone() {
                Some(view) => view,
                None => make(self, window, cx),
            };
            self.sidebar().open = true;
            view.update(cx, |view, cx| view.enter(window, cx));
        }
        cx.notify();
    }
}

fn make<H: SidebarHost>(
    host: &mut H,
    window: &mut Window,
    cx: &mut Context<H>,
) -> Entity<Assistant> {
    let surface = host.surface(cx);
    let view = cx.new(|cx| Assistant::new(surface, window, cx));
    let closed = cx.subscribe(&view, |host, _, _: &Closed, cx| {
        host.sidebar().open = false;
        cx.notify();
    });
    let changed = host.tell(view.downgrade(), cx);
    let focus = view.focus_handle(cx);
    let sidebar = host.sidebar();
    sidebar.view = Some(view.clone());
    sidebar.focus = Some(focus);
    sidebar._subscriptions.extend([closed, changed]);
    view
}

impl Sidebar {
    pub(crate) fn new<H: SidebarHost>(cx: &mut Context<H>) -> Self {
        let width = prefs::current(cx).width().unwrap_or(WIDTH);
        let split = cx.new(|_| {
            SplitState::new(SplitAxis::Horizontal)
                .pane(SplitPane::new().min(px(FILE)).grows())
                .pane(
                    SplitPane::new()
                        .size(px(width.clamp(LEAST, MOST)))
                        .min(px(LEAST))
                        .max(px(MOST)),
                )
        });
        let resized = cx.subscribe(&split, |_, split, event, cx| {
            if let SplitEvent::Resized { .. } = event
                && let Some(width) = split.read(cx).size(1)
            {
                prefs::update(cx, |prefs| prefs.set_width(f32::from(width)));
            }
        });
        Sidebar {
            view: None,
            focus: None,
            open: false,
            split,
            _subscriptions: vec![resized],
        }
    }

    /// Another file took the place of the open one.
    pub(crate) fn file_replaced(&self, cx: &mut App) {
        if let Some(view) = &self.view {
            view.update(cx, |view, cx| view.file_replaced(cx));
        }
    }

    /// Whether it is open, shown or covered by another pane the window
    /// has on its right.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// How wide it is when it shows.
    pub(crate) fn width(&self, cx: &App) -> Pixels {
        self.split
            .read(cx)
            .size(1)
            .unwrap_or_else(|| px(prefs::current(cx).width().unwrap_or(WIDTH)))
    }

    /// Whether the user is in it, rather than in the file.
    pub(crate) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        let focus = self.focus.as_ref();
        focus.is_some_and(|focus| focus.contains_focused(window, cx))
    }

    /// `file` with the sidebar at its right, while that is open.
    pub(crate) fn beside(&self, file: AnyElement) -> AnyElement {
        match &self.view {
            Some(view) if self.open => Split::new("assistant-split", &self.split)
                .pane(file)
                .named_pane("AI 助手", view.clone())
                .size_full()
                .into_any_element(),
            _ => file,
        }
    }

    /// The title bar's button.
    pub(crate) fn button<H: SidebarHost>(&self, cx: &mut Context<H>) -> Button {
        let tooltip = if cfg!(target_os = "macos") {
            "AI 助手 (Cmd+Option+I)"
        } else {
            "AI 助手 (Alt+I)"
        };
        Button::new("assistant-toggle")
            .ghost()
            .icon(IconName::Sparkles)
            .accessibility_label("AI 助手")
            .tooltip(tooltip)
            .selected(self.open)
            .on_click(cx.listener(|host, _, window, cx| {
                host.toggle_assistant(&ToggleAssistant, window, cx);
            }))
    }

    /// The assistant, while it shows.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> Option<Entity<Assistant>> {
        self.view.clone().filter(|_| self.open)
    }

    /// The assistant, shown or not.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> Option<Entity<Assistant>> {
        self.view.clone()
    }
}
