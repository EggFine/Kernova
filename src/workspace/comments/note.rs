//! The notes among the cards that say what was formatted anew, which nothing
//! in the text shows.

use super::{CommentCards, NOTE};
use crate::workspace::byline::Byline;
use crate::workspace::revisions::describe;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;
use kernova_document::TrackedChange;
use neo_ui::tooltip;

impl CommentCards {
    /// One line. A click selects the text it is about and opens its card.
    pub(super) fn draw_note(&self, change: &TrackedChange, cx: &mut Context<Self>) -> AnyElement {
        let editor = self.editor.read(cx);
        let by = Byline::new(&change.by, editor.color_of(&change.by.author));
        let did = describe(editor.document(), change);
        let when = by.written.as_ref().map(|written| &written.full);
        let whole = match when {
            Some(when) => format!("{} {when}\n{did}", by.name),
            None => format!("{}\n{did}", by.name),
        };
        let start = change.range.start;
        let id = format!("note-{}-{}-{:?}", start.block, start.offset, change.kind);
        let change = change.clone();
        let theme = cx.theme();
        let words = h_flex()
            .id(ElementId::Name(id.into()))
            .h_full()
            .max_w_full()
            .min_w_0()
            .gap_1p5()
            .px_2()
            .rounded(neo_look::radius_md(cx))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .hover(|note| note.border_color(by.color.opacity(0.6)))
            .cursor_pointer()
            .block_mouse_except_scroll()
            .role(Role::Button)
            .aria_label(whole.replace('\n', "，"))
            .tooltip(tooltip(whole))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor.update(cx, |editor, cx| {
                    editor.go_to_change(&change, window, cx);
                });
                this.change_card
                    .update(cx, |card, cx| card.show_by_text(change.clone(), cx));
                this.focus_text(window, cx);
            }))
            .child(by.dot(cx).size_2())
            .child(div().min_w_0().truncate().text_xs().child(did))
            .test_support();
        h_flex().h(NOTE).w_full().child(words).into_any_element()
    }
}
