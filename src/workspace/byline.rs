//! Who did something and when, as the cards of comments and tracked changes
//! are headed.

use crate::author::{self, Written};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;
use kernova_document::Stamp;
use neo_ui::tooltip;

#[derive(Clone, PartialEq)]
pub(super) struct Byline {
    pub name: SharedString,
    pub initials: SharedString,
    pub color: Hsla,
    pub written: Option<Written>,
}

impl Byline {
    /// Who did something, in the colour of what they do.
    pub(super) fn new(by: &Stamp, color: Hsla) -> Self {
        let now = author::now();
        Byline {
            name: match by.author.name().trim() {
                "" => "未署名".into(),
                name => name.to_owned().into(),
            },
            initials: by.author.initials().into(),
            color,
            written: by.at.map(|at| author::written(at, now)),
        }
    }

    /// A dot in the colour, which has a rim where it could not be seen on
    /// what is dark.
    pub(super) fn dot(&self, cx: &App) -> Div {
        let rim = match cx.theme().is_dark() {
            true => white().opacity(0.3),
            false => transparent_black(),
        };
        div()
            .flex_none()
            .rounded_full()
            .bg(self.color)
            .border_1()
            .border_color(rim)
    }

    /// Draws it in a line. `id` is the time's, which says all of it when the
    /// pointer is on it.
    pub(super) fn draw(&self, id: impl Into<ElementId>, cx: &App) -> Div {
        let theme = cx.theme();
        let portrait = self
            .dot(cx)
            .size_6()
            .flex()
            .items_center()
            .justify_center()
            .text_color(white())
            .text_size(rems(0.625))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.initials.clone());
        let name = div()
            .min_w_0()
            .truncate()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(self.name.clone());
        let time = self.written.as_ref().map(|written| {
            div()
                .id(id)
                .flex_none()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(written.short.clone())
                .tooltip(tooltip(written.full.clone()))
        });
        let words = h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .items_baseline()
            .child(name)
            .children(time);
        h_flex()
            .h_6()
            .gap_2()
            .min_w_0()
            .child(portrait)
            .child(words)
    }
}
