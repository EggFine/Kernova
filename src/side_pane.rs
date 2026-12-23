//! The pane down a window's right side, as every window has them: the
//! title over a line, the pane's own buttons and the close at the right of
//! it, and what it holds under. AI 助手 set the look; 样式 in documents
//! and 设置形状格式 in slides wear the same, so side by side they read as
//! one kind of thing.

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_ui::Button;
use std::rc::Rc;

/// What the close does.
type OnClose = Rc<dyn Fn(&mut Window, &mut App)>;

/// The pane's top row: its title, its buttons and its close, over a line.
#[derive(IntoElement)]
pub(crate) struct PaneHeader {
    id: SharedString,
    title: SharedString,
    buttons: Vec<AnyElement>,
    close: Option<(SharedString, SharedString, OnClose)>,
}

impl PaneHeader {
    pub(crate) fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        PaneHeader {
            id: id.into(),
            title: title.into(),
            buttons: Vec::new(),
            close: None,
        }
    }

    /// A button of the pane's own, before the close: a small ghost one.
    #[allow(dead_code)] // The documents' 样式 pane takes it.
    pub(crate) fn button(mut self, button: impl IntoElement) -> Self {
        self.buttons.push(button.into_any_element());
        self
    }

    /// The close, named `label` for a screen reader, with `tooltip` (its
    /// keys, where it has some).
    pub(crate) fn on_close(
        mut self,
        label: impl Into<SharedString>,
        tooltip: impl Into<SharedString>,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.close = Some((label.into(), tooltip.into(), Rc::new(on_close)));
        self
    }
}

impl RenderOnce for PaneHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let close = self.close.map(|(label, tooltip, on_close)| {
            Button::new(SharedString::from(format!("{}-close", self.id)))
                .ghost()
                .small()
                .icon(IconName::X)
                .accessibility_label(label)
                .tooltip(tooltip)
                .on_click(move |_, window, cx| on_close(window, cx))
        });
        h_flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .pl_3()
            .pr_1p5()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .children(self.buttons)
            .children(close)
    }
}

/// A pane: its header over what it holds, the line down its left where it
/// stands beside the file on its own rather than in a split that draws
/// one.
#[derive(IntoElement)]
pub(crate) struct SidePane {
    id: SharedString,
    title: SharedString,
    header: PaneHeader,
    width: Option<Pixels>,
    body: Vec<AnyElement>,
}

impl SidePane {
    pub(crate) fn new(id: impl Into<SharedString>, header: PaneHeader) -> Self {
        SidePane {
            id: id.into(),
            title: header.title.clone(),
            header,
            width: None,
            body: Vec::new(),
        }
    }

    /// How wide it is, where no split sizes it.
    pub(crate) fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub(crate) fn child(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    pub(crate) fn children(mut self, elements: impl IntoIterator<Item = AnyElement>) -> Self {
        self.body.extend(elements);
        self
    }
}

impl RenderOnce for SidePane {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .id(self.id)
            .role(Role::Region)
            .aria_label(self.title)
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.foreground)
            .map(|pane| match self.width {
                Some(width) => pane
                    .w(width)
                    .flex_none()
                    .border_l_1()
                    .border_color(theme.border),
                None => pane.size_full(),
            })
            .child(self.header)
            .children(self.body)
            .test_support()
    }
}
