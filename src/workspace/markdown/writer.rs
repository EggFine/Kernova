//! Host the platform input client on the typeset surface. Only a confirmed
//! edit touches the source editor, so both panes share undo and recovery.
use super::*;
use gpui_kit::component::text::CaretAffinity;
use std::cell::Cell;

mod ime;
mod keyboard;

#[derive(Default)]
pub(super) struct Writer {
    pub(super) active: bool,
    pub(super) composing: Option<Composition>,
    pub(super) affinity: CaretAffinity,
    pub(super) anchor: Option<usize>,
    pub(super) bounds: Cell<Bounds<Pixels>>,
    pub(super) follow: Cell<bool>,
}

pub(super) struct Composition {
    at: Range<usize>,
    text: String,
    selection: Range<usize>,
}

impl Writer {
    pub(super) fn deactivate(&mut self) {
        self.active = false;
        self.composing = None;
        self.anchor = None;
    }
}

fn anchor(e: &EditorState) -> usize {
    if e.is_selection_reversed() {
        e.selected_range().end
    } else {
        e.selected_range().start
    }
}

impl Markdown {
    pub(super) fn body(&self, cx: &App) -> usize {
        if self.revision == self.indexed {
            return self.index.body;
        }
        if self.frame.current(self.revision) {
            return self.frame.body;
        }
        sync::body_offset(self.input.read(cx).text())
    }

    fn visible_start(&self, at: usize, cx: &App) -> usize {
        let text = self.input.read(cx).text();
        let row = text.offset_to_point(at).row;
        let start = text.line_start_offset(row);
        if start != at || start == text.len() {
            return at;
        }
        let prefix = text.slice_line(row).chars().take(96).collect::<String>();
        let skip = edit::writing_prefix(&prefix);
        if skip > 0 && !self.literal(start, cx) {
            start + skip
        } else {
            at
        }
    }

    pub(super) fn ensure_body(&self, cx: &mut App) {
        let body = self.body(cx);
        let e = self.input.read(cx);
        let selection = e.selected_range();
        if selection.start < body || selection.is_empty() {
            let target = self.visible_start(selection.start.max(body), cx);
            if target != selection.start {
                self.select(target, target, cx);
            }
        }
    }

    pub(super) fn select(&self, from: usize, to: usize, cx: &mut App) {
        self.input.update(cx, |e, cx| {
            e.set_selected_range_with_direction(from.min(to)..from.max(to), from > to, cx)
        });
    }

    fn hit(
        &self,
        p: Point<Pixels>,
        cx: &App,
    ) -> Option<(usize, CaretAffinity, Option<Range<usize>>)> {
        if !self.frame.current(self.revision) || self.frame.painted.get() != self.revision {
            return None;
        }
        let view = self.preview.read(cx);
        let hit = view.source_offset_for_point(p)?;
        Some((
            self.frame.offset(hit.offset()),
            hit.affinity(),
            hit.atom().map(|r| self.frame.absolute(r)),
        ))
    }

    pub(super) fn caret(&self, at: usize, cx: &App) -> Option<Bounds<Pixels>> {
        if !self.frame.current(self.revision) {
            return None;
        }
        let local = self.frame.local(at)?;
        self.preview
            .read(cx)
            .bounds_for_source_offset(local, self.writer.affinity)
    }

    /// Align the source viewport without disturbing either selection.
    /// Prefer actual row geometry, then estimate from the current viewport
    /// for a distant row which has not been laid out yet.
    fn follow_writer(&self, bounds: Bounds<Pixels>, cx: &mut App) {
        if !self.writer.follow.replace(false) || self.paused || !self.writer.active {
            return;
        }
        let Some((at, _, _)) = self.hit(bounds.center(), cx) else {
            return;
        };
        let e = self.input.read(cx);
        let row = e.text().offset_to_point(at).row;
        let center = e.input_bounds().center();
        let height = e.line_height().unwrap_or(px(20.));
        let delta = if let Some(r) = e.row_bounds(row) {
            center.y - r.center().y
        } else {
            let (current, _) = e.index_for_mouse_position(center);
            let base = e.text().offset_to_point(current).row;
            height * (base as f32 - row as f32)
        };
        if f32::from(delta).abs() > f32::from(height) {
            self.input.update(cx, |e, cx| {
                e.scroll_by_y_f64(f64::from(f32::from(delta)), cx)
            });
        }
    }

    fn paint_writer(&self, bounds: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        self.frame.paint();
        self.writer.bounds.set(bounds);
        if !self.writer.active || !self.preview_focus.is_focused(w) {
            return;
        }
        let e = self.input.read(cx);
        let empty = e.selected_range().is_empty();
        let mut pos = match self.caret(e.cursor(), cx) {
            Some(b) => b,
            None if e.text().len() == self.body(cx)
                || self.preview.read(cx).rendered_text().is_empty() =>
            {
                Bounds::new(
                    bounds.origin + point(w.rem_size() * 1.25, w.rem_size()),
                    size(px(1.), w.rem_size() * 1.5),
                )
            }
            None => return,
        };
        pos.size.width = px(1.5);
        let fg = cx.theme().foreground;
        let bg = cx.theme().background;
        let primary = cx.theme().primary;
        w.with_content_mask(Some(ContentMask { bounds }), |w| {
            if let Some(marked) = &self.writer.composing {
                let run = TextRun {
                    len: marked.text.len(),
                    font: w.text_style().font(),
                    color: fg,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = w.text_system().shape_line(
                    marked.text.clone().into(),
                    w.rem_size(),
                    &[run],
                    None,
                );
                let back = Bounds::new(pos.origin, size(shaped.width, pos.size.height));
                w.paint_quad(fill(back, bg));
                let _ = shaped.paint(pos.origin, pos.size.height, TextAlign::Left, None, w, cx);
                w.paint_quad(fill(
                    Bounds::new(
                        point(pos.left(), pos.bottom() - px(1.)),
                        size(shaped.width, px(1.)),
                    ),
                    primary,
                ));
                pos.origin.x += shaped.x_for_index(marked.selection.end);
            }
            if empty || self.writer.composing.is_some() {
                w.paint_quad(fill(pos, primary));
            }
        });
    }
}

impl Workspace {
    pub(super) fn writer_canvas(
        &self,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let workspace = cx.entity();
        let id = self.markdown.as_ref().unwrap().input.entity_id();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let Some(md) = workspace
                    .read(cx)
                    .markdown
                    .as_ref()
                    .filter(|md| md.input.entity_id() == id)
                else {
                    return;
                };
                if editable && md.preview_focus.is_focused(w) {
                    w.handle_input(
                        &md.preview_focus,
                        ElementInputHandler::new(bounds, workspace.clone()),
                        cx,
                    );
                }
                if md.mode(w) == Mode::Split {
                    // Nested scroll containers consume wheel events in the
                    // bubble phase, so observe the gesture before dispatch.
                    let source = md.input.read(cx).input_bounds();
                    let weak = workspace.downgrade();
                    w.on_mouse_event(move |ev: &ScrollEvent, phase, _, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let right = bounds.contains(&ev.position);
                        if !right && !source.contains(&ev.position) {
                            return;
                        }
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(md) = &mut this.markdown
                                && md.input.entity_id() == id
                            {
                                if right != md.writer.active {
                                    md.paused = true;
                                }
                                md.writer.follow.set(right && !md.paused);
                                cx.notify();
                            }
                        });
                    });
                }
                // Shaping marked text may require mutable App access.
                workspace.update(cx, |this, cx| {
                    if let Some(md) = &this.markdown {
                        md.paint_writer(bounds, w, cx);
                        md.follow_writer(bounds, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    pub(super) fn writer_down(
        &mut self,
        ev: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.modifiers.control || ev.modifiers.platform {
            return;
        }
        let Some(md) = &mut self.markdown else {
            return;
        };
        md.writer.active = true;
        md.writer.composing = None;
        md.writer.anchor = None;
        md.paused = false;
        w.focus(&md.preview_focus, cx);
        let e = md.input.read(cx);
        if let Some((at, affinity, atom)) = md.hit(ev.position, cx) {
            let start = if ev.modifiers.shift { anchor(e) } else { at };
            md.writer.affinity = affinity;
            let selected = if ev.click_count >= 3 {
                let row = e.text().offset_to_point(at).row;
                Some(e.text().line_start_offset(row)..e.text().line_end_offset(row))
            } else if ev.click_count == 2 {
                e.text().word_range(at)
            } else {
                atom
            };
            if let Some(r) = selected {
                md.select(r.start, r.end, cx);
            } else {
                md.writer.anchor = Some(start);
                md.select(start, at, cx);
            }
        } else {
            // An old frame has no trustworthy insertion point.
            md.ensure_body(cx);
            md.reveal(md.input.read(cx).cursor(), cx);
        }
        cx.notify();
    }

    pub(super) fn writer_move(
        &mut self,
        ev: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            md.writer.anchor = None;
            return;
        }
        if let Some(start) = md.writer.anchor
            && let Some((to, affinity, _)) = md.hit(ev.position, cx)
        {
            md.writer.affinity = affinity;
            md.select(start, to, cx);
            cx.notify();
        }
    }

    pub(super) fn writer_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.writer.anchor = None;
        }
    }
}
