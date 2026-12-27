//! The mouse: clicks, dragging a selection or a scroll bar, and the wheel.

use super::{
    Editor, EditorEvent, SCROLLBAR_WIDTH, Selection, hyperlinks::HoveredLink, tables::ColumnBorder,
};
use crate::layout::Markup;
use crate::links;
use gpui_kit::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent,
    Window, px,
};
use kernova_document::Position;

/// How far selected text is dragged at least, so that a click that is not
/// quite still moves nothing.
const DRAGS_FROM: f64 = 4.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Drag {
    Text,
    Picture(super::pictures::PictureDrag),
    MovePicture(super::pictures::PictureMove),
    /// Selected text, pressed at a point in the window and not dragged yet.
    Held {
        at: Point<Pixels>,
    },
    /// Selected text, on its way to a position.
    Selected {
        to: Position,
        upstream: bool,
        /// Whether it stays where it is as well.
        copies: bool,
    },
    VerticalScrollbar {
        grab: Pixels,
    },
    HorizontalScrollbar {
        grab: Pixels,
    },
    /// A table column's right edge, now at `x` from its page's left edge, at
    /// 100%.
    Column {
        border: ColumnBorder,
        x: Pixels,
    },
}

impl Editor {
    fn scrollbar_at(&self, at: Point<Pixels>) -> Option<Drag> {
        let layout = self.layout.as_ref()?;
        let content = self.content_size(layout);
        let viewport = self.viewport;
        if content.height > viewport.size.height && at.x >= viewport.right() - SCROLLBAR_WIDTH {
            let (thumb_top, _) = thumb(viewport.size.height, content.height, self.scroll.y);
            return Some(Drag::VerticalScrollbar {
                grab: at.y - viewport.top() - thumb_top,
            });
        }
        if content.width > viewport.size.width && at.y >= viewport.bottom() - SCROLLBAR_WIDTH {
            let (thumb_left, _) = thumb(viewport.size.width, content.width, self.scroll.x);
            return Some(Drag::HorizontalScrollbar {
                grab: at.x - viewport.left() - thumb_left,
            });
        }
        None
    }

    pub(crate) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        window.focus(&self.focus_handle, cx);
        self.commit_composition();
        if let Some(drag) = self.scrollbar_at(event.position) {
            let (vertical, horizontal) = self.thumb_lengths();
            let grab_inside = match drag {
                Drag::VerticalScrollbar { grab } => grab >= px(0.) && grab <= vertical,
                Drag::HorizontalScrollbar { grab } => grab >= px(0.) && grab <= horizontal,
                _ => true,
            };
            let drag = if grab_inside {
                drag
            } else {
                // A click on the track centers the thumb there.
                match drag {
                    Drag::VerticalScrollbar { .. } => Drag::VerticalScrollbar {
                        grab: vertical / 2.,
                    },
                    Drag::HorizontalScrollbar { .. } => Drag::HorizontalScrollbar {
                        grab: horizontal / 2.,
                    },
                    other => other,
                }
            };
            self.drag = Some(drag);
            self.drag_scrollbar(drag, event.position, cx);
            return;
        }
        if event.modifiers.secondary(cx)
            && event.click_count == 1
            && let Some(address) = self.link_at(event.position)
        {
            if links::opens(&address) {
                cx.open_url(&address);
            }
            return;
        }
        if self.is_on_change_bar(event.position) {
            let markup = match self.markup() {
                Markup::All => Markup::Simple,
                _ => Markup::All,
            };
            self.set_markup(markup, window, cx);
            self.autoscroll = false;
            return;
        }
        if (event.modifiers.secondary(cx) || event.modifiers.shift)
            && self.toggle_picture(event.position, cx)
        {
            return;
        }
        if let Some(drag) = self.picture_drag(event.position) {
            self.drag = Some(Drag::Picture(drag));
            return;
        }
        if let Some(border) = self.column_border_at(event.position) {
            self.drag = Some(Drag::Column {
                border,
                x: border.x,
            });
            cx.notify();
            return;
        }
        let on = self.page_edge_at(event.position);
        let editing = self.page_text.is_some();
        // A header picture can cover the body, for example a watermark.
        // Keep the active story when grabbing it outside the header band.
        if editing
            && event.click_count == 1
            && !event.modifiers.shift
            && self.click_picture(event.position, window, cx)
        {
            self.drag = Some(Drag::Held { at: event.position });
            return;
        }
        if let Some((edge, page)) = on
            && (editing || event.click_count == 2)
        {
            // Double-clicking a header or footer edits it, as in Word; while
            // one is edited, a click goes to whichever is clicked.
            self.edit_page_text(edge, page, window, cx);
        } else if editing {
            // As in Word, only a double click goes back to the body.
            if event.click_count < 2 {
                return;
            }
            self.end_page_text_edit(window, cx);
        }
        if !event.modifiers.shift && self.click_picture(event.position, window, cx) {
            self.drag = Some(Drag::Held { at: event.position });
            return;
        }
        let Some((pos, upstream)) = self.window_hit(event.position) else {
            return;
        };
        match event.click_count {
            _ if editing != self.page_text.is_some() => {
                self.move_head(pos, upstream, false, window, cx)
            }
            0 | 1 if !event.modifiers.shift && self.is_on_selected(event.position) => {
                let at = event.position;
                self.drag = Some(Drag::Held { at });
                return;
            }
            0 | 1 => self.move_head(pos, upstream, event.modifiers.shift, window, cx),
            2 => {
                let (anchor, head) = self.word_around(pos);
                let upstream = false;
                self.select(
                    Selection {
                        anchor,
                        head,
                        upstream,
                    },
                    window,
                    cx,
                );
            }
            _ => {
                let len = self.paragraph_text(pos.block).len();
                self.select(
                    Selection {
                        anchor: Position::new(pos.block, 0),
                        head: Position::new(pos.block, len),
                        upstream: false,
                    },
                    window,
                    cx,
                );
            }
        }
        // A click keeps the view where it is, as in Word, even when the
        // cursor lands on text out of sight, such as the end of the text
        // above blank paper. Typing brings the cursor into view.
        self.autoscroll = false;
        self.drag = Some(Drag::Text);
    }

    pub(crate) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag else {
            let picture = self.picture_pointer(event.position);
            if self.picture_cursor != picture {
                self.picture_cursor = picture;
                cx.notify();
            }
            let hover = self.column_border_at(event.position);
            if hover != self.column_hover {
                self.column_hover = hover;
                cx.notify();
            }
            self.hover_change(Some(event.position), cx);
            let on_selected = self.is_on_selected(event.position);
            if on_selected != self.selected_hover {
                self.selected_hover = on_selected;
                cx.notify();
            }
            let on_bar = self.is_on_change_bar(event.position);
            if on_bar != self.bar_hover {
                self.bar_hover = on_bar;
                cx.notify();
            }
            let ready = event.modifiers.secondary(cx);
            let link = self.link_at(event.position);
            let same = match (&self.hovered_link, &link) {
                (Some(shown), Some(address)) => shown.address == *address && shown.ready == ready,
                (None, None) => true,
                _ => false,
            };
            if !same {
                // The address shows where the pointer met the link.
                let at = match &self.hovered_link {
                    Some(shown) if link.as_ref() == Some(&shown.address) => shown.at,
                    _ => event.position - self.viewport.origin,
                };
                self.hovered_link = link.map(|address| HoveredLink { address, at, ready });
                cx.notify();
            }
            return;
        };
        self.hover_change(None, cx);
        if self.hovered_link.take().is_some() {
            cx.notify();
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        match drag {
            Drag::Picture(drag) => {
                self.drag = Some(Drag::Picture(drag.update(event.position)));
                cx.notify();
            }
            Drag::Held { at } if (event.position - at).magnitude() < DRAGS_FROM => {}
            Drag::MovePicture(drag) => {
                self.move_picture_preview(drag, event.position, event.modifiers, cx);
            }
            Drag::Held { .. } | Drag::Selected { .. } => {
                if let Drag::Held { at } = drag
                    && let Some(drag) = self.start_picture_move(at)
                {
                    self.move_picture_preview(drag, event.position, event.modifiers, cx);
                    return;
                }
                let Some((to, upstream)) = self.window_hit(event.position) else {
                    return;
                };
                self.drag = Some(Drag::Selected {
                    to,
                    upstream,
                    copies: event.modifiers.secondary(cx),
                });
                if !self.viewport.contains(&event.position)
                    && let Some(layout) = self.layout.clone()
                {
                    self.reveal(&layout, to, upstream);
                }
                cx.notify();
            }
            Drag::Column { border, .. } => {
                let Some(layout) = self.layout.as_ref() else {
                    return;
                };
                // From the page the drag started on, wherever the pointer is.
                let page = border.page.min(layout.page_count() - 1);
                let width = layout.pages[page].geometry.width;
                let x = self.x_on_page(layout, page, event.position);
                let x = x.clamp(px(0.), width);
                self.drag = Some(Drag::Column { border, x });
                cx.notify();
            }
            Drag::Text => {
                if let Some((pos, upstream)) = self.window_hit(event.position)
                    && pos != self.selection.head
                {
                    self.move_head(pos, upstream, true, window, cx);
                    // Dragging past the edge of the view scrolls it.
                    self.autoscroll = !self.viewport.contains(&event.position);
                }
            }
            _ => self.drag_scrollbar(drag, event.position, cx),
        }
    }

    pub(crate) fn mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut drag = self.drag.take();
        // Selected text that was only clicked on is no longer selected.
        if let Some(Drag::Held { at }) = drag {
            if self.selected_picture().is_some() {
                cx.notify();
                return;
            }
            if let Some((pos, upstream)) = self.window_hit(at) {
                self.move_head(pos, upstream, false, window, cx);
                self.autoscroll = false;
            }
            drag = Some(Drag::Text);
        }
        match drag {
            Some(Drag::MovePicture(mut drag)) => {
                drag.at = event.position;
                drag.copies = event.modifiers.secondary(cx);
                drag.snap = !event.modifiers.alt;
                drag.finish(self, window, cx);
                cx.notify();
            }
            Some(Drag::Picture(drag)) => {
                drag.update(event.position).finish(self, window, cx);
                cx.notify();
            }
            Some(Drag::Selected { to, .. }) => {
                let copies = event.modifiers.secondary(cx);
                self.drop_selected(to, copies, window, cx);
                self.autoscroll = false;
                cx.notify();
            }
            Some(Drag::Column { border, x }) => {
                self.resize_column(border, x - border.x, window, cx);
                cx.notify();
            }
            // Text selected with the format painter in hand takes its format.
            Some(Drag::Text) => {
                self.paint_selected(window, cx);
                if let Some(id) = self
                    .active_comment()
                    .filter(|_| self.selection.is_collapsed())
                {
                    cx.emit(EditorEvent::CommentClicked(id));
                }
            }
            other => self.drag = other,
        }
    }

    /// Leaves selected text that is being dragged where it is. Returns
    /// whether there is any.
    pub(super) fn stop_dragging_text(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cropping || matches!(self.drag, Some(Drag::Picture(_) | Drag::MovePicture(_))) {
            self.cropping = false;
            self.drag = None;
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
            return true;
        }
        let is_text = matches!(self.drag, Some(Drag::Held { .. } | Drag::Selected { .. }));
        if is_text {
            self.drag = None;
            cx.notify();
        }
        is_text
    }

    pub(crate) fn scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(px(40.));
        if event.modifiers.control || event.modifiers.platform {
            let step = if delta.y > px(0.) { 0.1 } else { -0.1 };
            if delta.y != px(0.) {
                self.set_zoom(self.zoom + step, cx);
            }
            return;
        }
        let (dx, dy) = if event.modifiers.shift && delta.x == px(0.) {
            (delta.y, px(0.))
        } else {
            (delta.x, delta.y)
        };
        self.scroll.x -= dx;
        self.scroll.y -= dy;
        if let Some(layout) = self.layout.clone() {
            self.clamp_scroll(&layout);
        }
        cx.notify();
    }

    /// Thumb lengths of the vertical and horizontal scroll bars.
    fn thumb_lengths(&self) -> (Pixels, Pixels) {
        let Some(layout) = self.layout.as_ref() else {
            return (px(0.), px(0.));
        };
        let content = self.content_size(layout);
        let (_, vertical) = thumb(self.viewport.size.height, content.height, self.scroll.y);
        let (_, horizontal) = thumb(self.viewport.size.width, content.width, self.scroll.x);
        (vertical, horizontal)
    }

    fn drag_scrollbar(&mut self, drag: Drag, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let content = self.content_size(&layout);
        match drag {
            Drag::VerticalScrollbar { grab } => {
                let track = self.viewport.size.height;
                let (_, length) = thumb(track, content.height, self.scroll.y);
                let top = at.y - self.viewport.top() - grab;
                let ratio = f32::from(top) / f32::from((track - length).max(px(1.)));
                self.scroll.y = (content.height - track).max(px(0.)) * ratio;
            }
            Drag::HorizontalScrollbar { grab } => {
                let track = self.viewport.size.width;
                let (_, length) = thumb(track, content.width, self.scroll.x);
                let left = at.x - self.viewport.left() - grab;
                let ratio = f32::from(left) / f32::from((track - length).max(px(1.)));
                self.scroll.x = (content.width - track).max(px(0.)) * ratio;
            }
            _ => {}
        }
        self.clamp_scroll(&layout);
        cx.notify();
    }
}

/// Start and length of a scroll bar thumb along a track.
pub(crate) fn thumb(track: Pixels, content: Pixels, scroll: Pixels) -> (Pixels, Pixels) {
    if content <= track || content <= px(0.) {
        return (px(0.), track);
    }
    let length = (track * (f32::from(track) / f32::from(content)))
        .max(px(32.))
        .min(track);
    let ratio = f32::from(scroll) / f32::from(content - track);
    ((track - length) * ratio.clamp(0.0, 1.0), length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_thumb() {
        let (start, length) = thumb(px(100.), px(400.), px(150.));
        assert_eq!(length, px(32.).max(px(25.)));
        assert!(start > px(0.) && start < px(100.) - length);
        assert_eq!(thumb(px(100.), px(50.), px(0.)), (px(0.), px(100.)));
    }
}
