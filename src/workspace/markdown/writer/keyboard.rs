use super::*;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

/// Move over one user-perceived character, even when its combining
/// marks or emoji sequence span several rope chunks.
fn step(text: &input::Rope, at: usize, forward: bool) -> usize {
    if forward && at == text.len() || !forward && at == 0 {
        return at;
    }
    let mut it = GraphemeCursor::new(at, text.len(), true);
    let (mut chunk, mut base) = text.chunk(if forward { at } else { at - 1 });
    loop {
        match if forward {
            it.next_boundary(chunk, base)
        } else {
            it.prev_boundary(chunk, base)
        } {
            Ok(v) => return v.unwrap_or(if forward { text.len() } else { 0 }),
            Err(GraphemeIncomplete::NextChunk) => (chunk, base) = text.chunk(base + chunk.len()),
            Err(GraphemeIncomplete::PrevChunk) => (chunk, base) = text.chunk(base - 1),
            Err(GraphemeIncomplete::PreContext(end)) => {
                let (part, start) = text.chunk(end - 1);
                it.provide_context(&part[..end - start], start);
            }
            Err(_) => return at,
        }
    }
}

impl Markdown {
    pub(super) fn visual_change(&self, at: Range<usize>, typed: &str, cx: &App) -> Change {
        if at.is_empty() || self.revision != self.indexed {
            return Change::wrap(at, typed, "", "");
        }
        edit::visual_change(self.input.read(cx).text(), &self.index.spans, at, typed)
    }

    /// When the caret is immediately beside a delimiter, skip that
    /// delimiter without making it part of a one-character deletion.
    fn adjacent(&self, forward: bool, cx: &App) -> Range<usize> {
        let e = self.input.read(cx);
        let mut pos = e.cursor();
        let text = e.text();
        let body = self.body(cx);
        let rendered = self.preview.read(cx).rendered_text();
        for _ in 0..512 {
            let next = step(text, pos, forward).max(body);
            let at = pos.min(next)..pos.max(next);
            if next == pos
                || !self.frame.current(self.revision)
                || text.char_at(at.start).is_some_and(char::is_whitespace)
                || self.frame.visible(at.clone(), &rendered).is_some()
            {
                return at;
            }
            pos = next;
        }
        pos..pos
    }

    fn erase(&self, forward: bool, w: &mut Window, cx: &mut App) {
        let e = self.input.read(cx);
        let mut at = e.selected_range();
        if at.is_empty() {
            at = self.adjacent(forward, cx);
        }
        if at.is_empty() || at.start < self.body(cx) {
            return;
        }
        self.replace(self.visual_change(at, "", cx), w, cx);
    }

    pub(in crate::workspace::markdown) fn literal(&self, at: usize, cx: &App) -> bool {
        if self.indexed == self.revision {
            self.index.literal_at(at)
        } else {
            Index::source_literal_at(&self.input.read(cx).value(), at)
        }
    }

    fn newline(&self, plain: bool, w: &mut Window, cx: &mut App) {
        let e = self.input.read(cx);
        let selected = e.selected_range();
        let start = e
            .text()
            .line_start_offset(e.text().offset_to_point(selected.start).row);
        let prefix = e.text().slice(start..selected.start).to_string();
        let end = e
            .text()
            .line_end_offset(e.text().offset_to_point(selected.end).row);
        if !plain
            && selected.is_empty()
            && let Some(edit) =
                edit::continuation(&prefix, selected.start, |at| self.literal(at, cx))
            && (selected.start == end || !edit.value.is_empty())
        {
            self.replace(edit, w, cx);
            return;
        }
        self.replace(Change::wrap(selected, "\n", "", ""), w, cx);
    }

    fn indent(&self, back: bool, w: &mut Window, cx: &mut App) {
        let e = self.input.read(cx);
        let text = e.text();
        let selection = e.selected_range();
        let row = text.offset_to_point(selection.start).row;
        let last = text.offset_to_point(selection.end).row;
        let start = text.line_start_offset(row);
        if !back && self.literal(selection.start, cx) && selection.is_empty() {
            self.replace(Change::wrap(selection, "\t", "", ""), w, cx);
            return;
        }
        let end = text.line_end_offset(last);
        let mut delta = 0isize;
        let mut first = 0;
        let mut lines = Vec::new();
        for (i, line) in text.slice(start..end).to_string().split('\n').enumerate() {
            let updated = if back {
                line.strip_prefix("  ")
                    .or_else(|| line.strip_prefix([' ', '\t']))
                    .unwrap_or(line)
                    .to_string()
            } else {
                format!("  {line}")
            };
            delta += updated.len() as isize - line.len() as isize;
            if i == 0 {
                first = delta;
            }
            lines.push(updated);
        }
        let from = selection.start.saturating_add_signed(first).max(start);
        let to = selection.end.saturating_add_signed(delta).max(from);
        self.replace(
            Change {
                at: start..end,
                value: lines.join("\n"),
                select: from..to,
            },
            w,
            cx,
        );
    }

    fn navigate(&mut self, key: &str, shift: bool, command: bool, cx: &mut App) {
        let e = self.input.read(cx);
        let cursor = e.cursor();
        let text = e.text();
        let row = text.offset_to_point(cursor).row;
        let range = e.selected_range();
        let body = self.body(cx);
        let forward = matches!(key, "right" | "down" | "end");
        let mut affinity = if forward {
            CaretAffinity::Upstream
        } else {
            CaretAffinity::Downstream
        };
        let next = match key {
            "home" if command => self.visible_start(body, cx),
            "end" if command => text.len(),
            "home" => self.visible_start(text.line_start_offset(row), cx),
            "end" => text.line_end_offset(row),
            "left" | "right" if !shift && !range.is_empty() => {
                if forward {
                    range.end
                } else {
                    range.start
                }
            }
            "left" | "right" => {
                let at = self.adjacent(forward, cx);
                let word = if command {
                    text.word_range(at.start).unwrap_or(at)
                } else {
                    at
                };
                if forward { word.end } else { word.start }
            }
            _ => {
                let hit = self.caret(cursor, cx).and_then(|b| {
                    let y = if forward {
                        b.bottom() + px(3.)
                    } else {
                        b.top() - px(3.)
                    };
                    self.hit(point(b.left(), y), cx)
                });
                if let Some((at, side, _)) = hit.filter(|(pos, _, _)| *pos != cursor) {
                    affinity = side;
                    at
                } else {
                    let mut p = text.offset_to_position(cursor);
                    p.line = if forward {
                        p.line + 1
                    } else {
                        p.line.saturating_sub(1)
                    };
                    text.position_to_offset(&p)
                }
            }
        }
        .max(body)
        .min(text.len());
        self.paused = false;
        self.writer.affinity = affinity;
        self.select(if shift { anchor(e) } else { next }, next, cx);
    }

    pub(in crate::workspace::markdown) fn copy_selected(&self, raw: bool, cx: &mut App) {
        let e = self.input.read(cx);
        let at = e.selected_range();
        if at.is_empty() {
            return;
        }
        let rendered = self.preview.read(cx).rendered_text();
        // A fully selected visible run can carry its original delimiters
        // to the Markdown clipboard, including a hidden link destination.
        let at = if raw
            && self.writer.active
            && self.indexed == self.revision
            && self.frame.current(self.revision)
            && let Some(visible) = self.frame.visible(at.clone(), &rendered)
        {
            self.index
                .spans
                .iter()
                .find(|(range, ink)| {
                    range.start <= at.start
                        && range.end >= at.end
                        && matches!(
                            ink,
                            Ink::Strong | Ink::Emphasis | Ink::Strike | Ink::Code | Ink::Link
                        )
                        && self.frame.visible(range.clone(), &rendered).as_ref() == Some(&visible)
                })
                .map_or(at, |(r, _)| r.clone())
        } else {
            at
        };
        let value = if !raw
            && self.frame.current(self.revision)
            && let Some(range) = self.frame.visible(at.clone(), &rendered)
        {
            rendered.as_str()[range].to_string()
        } else {
            e.text().slice(at).to_string()
        };
        cx.write_to_clipboard(ClipboardItem::new_string(value));
    }
}

impl Workspace {
    pub(in crate::workspace::markdown) fn writer_tab(
        &mut self,
        back: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(md) = &self.markdown
            && md.writing(w)
            && md.writer.composing.is_none()
            && !md.table_op(
                if back {
                    table::Op::Previous
                } else {
                    table::Op::Next
                },
                w,
                cx,
            )
        {
            md.indent(back, w, cx);
        }
    }

    pub(in crate::workspace::markdown) fn writer_key(
        &mut self,
        ev: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = self
            .markdown
            .as_mut()
            .filter(|md| md.writing(w) && md.preview_focus.is_focused(w))
        else {
            return;
        };
        let mods = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        let cmd = mods.control || mods.platform;
        if md.writer.composing.is_some() {
            if key == "escape" {
                md.writer.composing = None;
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        if mods.alt {
            return;
        }
        md.ensure_body(cx);
        match key {
            "left" | "right" | "up" | "down" | "home" | "end" => {
                md.navigate(key, mods.shift, cmd, cx)
            }
            "a" if cmd => md.select(md.body(cx), md.input.read(cx).text().len(), cx),
            "c" if cmd => md.copy_selected(mods.shift, cx),
            "x" if cmd => {
                md.copy_selected(false, cx);
                if !md.input.read(cx).selected_range().is_empty() {
                    md.erase(false, w, cx);
                }
            }
            "v" if cmd => {
                if !mods.shift && self.paste_picture(w, cx) {
                    cx.stop_propagation();
                    return;
                }
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace_text_in_range(None, &text, w, cx);
                }
            }
            "backspace" | "delete" => md.erase(key == "delete", w, cx),
            "enter" if !cmd => md.newline(mods.shift, w, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
