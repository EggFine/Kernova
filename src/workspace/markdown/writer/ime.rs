use super::*;

fn bytes(text: &input::Rope, range: Range<usize>) -> Range<usize> {
    let start = text.offset_utf16_to_offset(range.start);
    start..text.offset_utf16_to_offset(range.end).max(start)
}

fn units(text: &input::Rope, range: Range<usize>) -> Range<usize> {
    text.offset_to_offset_utf16(range.start)..text.offset_to_offset_utf16(range.end)
}

impl Markdown {
    // GPUI asks for the virtual document including the current preedit.
    // A rope clone shares the rest of the file, including long paragraphs.
    fn virtual_text(&self, cx: &App) -> input::Rope {
        let mut text = self.input.read(cx).text().clone();
        if let Some(mark) = &self.writer.composing {
            text.replace(mark.at.clone(), &mark.text);
        }
        text
    }

    fn ime_target(&self, requested: Option<Range<usize>>, cx: &App) -> Range<usize> {
        let e = self.input.read(cx);
        let at = if let Some(mark) = &self.writer.composing {
            mark.at.clone()
        } else {
            requested.map_or_else(|| e.selected_range(), |r| bytes(e.text(), r))
        };
        let body = self.body(cx);
        at.start.max(body)..at.end.max(body)
    }
}

impl EntityInputHandler for Workspace {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.markdown.as_ref()?.virtual_text(cx);
        let at = bytes(&text, range);
        *adjusted = Some(units(&text, at.clone()));
        Some(text.slice(at).to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let md = self.markdown.as_ref()?;
        let e = md.input.read(cx);
        let (range, reversed) = if let Some(mark) = &md.writer.composing {
            let start = mark.at.start;
            (
                units(
                    &md.virtual_text(cx),
                    start + mark.selection.start..start + mark.selection.end,
                ),
                false,
            )
        } else {
            (
                units(e.text(), e.selected_range()),
                e.is_selection_reversed(),
            )
        };
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let md = self.markdown.as_ref()?;
        let mark = md.writer.composing.as_ref()?;
        let start = md
            .input
            .read(cx)
            .text()
            .offset_to_offset_utf16(mark.at.start);
        Some(start..start + mark.text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.writer.composing = None;
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        typed: &str,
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
        let at = md.ime_target(range, cx);
        if md.writer.composing.take().is_some() && typed.is_empty() {
            cx.notify();
            return;
        }
        let value = typed.replace("\r\n", "\n").replace('\r', "\n");
        md.writer.affinity = CaretAffinity::Upstream;
        md.replace(md.visual_change(at, &value, cx), w, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        typed: &str,
        selection: Option<Range<usize>>,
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
        let at = md.ime_target(range, cx);
        md.writer.composing = (!typed.is_empty()).then(|| Composition {
            at,
            text: typed.into(),
            selection: selection.map_or(typed.len()..typed.len(), |r| {
                bytes(&input::Rope::from(typed), r)
            }),
        });
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let md = self.markdown.as_ref()?;
        let at = md.writer.composing.as_ref().map_or_else(
            || md.input.read(cx).text().offset_utf16_to_offset(range.start),
            |mark| mark.at.start,
        );
        let mut rect = md.caret(at, cx).unwrap_or_else(|| {
            Bounds::new(
                bounds.origin + point(w.rem_size() * 1.25, w.rem_size()),
                size(px(1.), w.rem_size() * 1.5),
            )
        });
        rect.size.width = px(1.);
        Some(rect)
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let md = self.markdown.as_ref()?;
        let (at, _, _) = md.hit(p, cx)?;
        Some(md.input.read(cx).text().offset_to_offset_utf16(at))
    }
}
