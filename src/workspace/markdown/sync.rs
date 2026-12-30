//! The editor owns the only writable text. Submit at most one version per
//! render, independently of file IO, syntax highlighting and the outline.
use super::*;
use gpui_kit::component::text::{RangeHighlight, RenderedText};
use kernova_markdown::writing::body_start;
use std::cell::Cell;

pub(super) const LARGE: usize = 128 * 1024;
// Reserve room for the display-only caret target below the synchronous
// replacement threshold. A new edit can preempt a pending full layout.
const SYNC_BYTES: usize = 4 * 1024;
const RADIUS: usize = (SYNC_BYTES - 4) / 2;
const BATCH: usize = 256 * 1024;
const PLACEHOLDER: char = '\u{200b}';

#[derive(Default)]
pub(super) struct Projection {
    pub(super) body: usize,
    start: usize,
    expected: String,
    pending_full: Option<String>,
    batch: Option<Batch>,
    pad: Option<usize>,
    sent: u64,
    ready: u64,
    full: bool,
    settle: Option<Task<()>>,
    indexed_source: Option<Arc<String>>,
    selection: Option<Range<usize>>,
    pub(super) painted: Cell<u64>,
    trace: Option<Trace>,
}

/// Parse large notes off screen. GPUI re-parses the last block when
/// appending, so it can continue a list or a fence across a boundary.
/// Only send the next part once the parser acknowledges the previous one.
/// Dropping this view cancels the remaining work without losing the caret.
struct Batch {
    view: Entity<TextViewState>,
    observer: Subscription,
    sent: usize,
}

/// GPUI Kit 1.2 sends *all* extensions of a nonempty prefix through its
/// streaming parser, even one letter at the end of a title. Under continuous
/// input this can keep the committed layout a version behind indefinitely.
/// Make a small append a synchronous replacement instead. Both updates run
/// inside one entity update, so neither observers nor paint see an empty view.
fn set_visible_text(
    view: &mut TextViewState,
    previous: &str,
    next: &str,
    cx: &mut Context<TextViewState>,
) {
    if next.len() <= SYNC_BYTES
        && !previous.is_empty()
        && next.len() > previous.len()
        && next.starts_with(previous)
    {
        view.set_text("", cx);
    }
    view.set_text(next, cx);
}

fn batch_end(source: &str, start: usize) -> usize {
    // Each acknowledged append also updates GPUI's index of the prefix.
    // Limit a 10 MiB note to eight such passes while retaining cancellation
    // points and the existing granularity for notes smaller than 2 MiB.
    let step = source.len().div_ceil(8).clamp(BATCH, 2 * 1024 * 1024);
    let offset = source.ceil_char_boundary((start + step).min(source.len()));
    source[offset..]
        .find("\n\n")
        .map_or(source.len(), |i| offset + i + 2)
}

fn streamable(source: &str) -> bool {
    // GPUI reparses the entire prefix on every append in the presence of
    // reference definitions or footnotes. Parse those documents only once.
    source.len() >= 2 * BATCH
        && batch_end(source, 0) < source.len()
        && !source.contains("]:")
        && !source.contains("[^")
}

/// Captured by task, link and code menu callbacks. A long document can
/// have two different source origins even within the same revision.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Location {
    file: EntityId,
    revision: u64,
    start: usize,
    pad: Option<usize>,
}

struct Trace {
    start: Instant,
    last: Cell<Option<u128>>,
    longest: Cell<u128>,
    stale: usize,
    source: Cell<u64>,
}

impl Projection {
    pub(super) fn primer(&self) -> Option<&Entity<TextViewState>> {
        self.batch.as_ref().filter(|b| b.sent == 0).map(|b| &b.view)
    }

    fn cancel_batch(&mut self) {
        if self.batch.take().is_some() {
            self.pending_full = None;
        }
    }

    pub(super) fn input(&mut self, revision: u64, queued: bool) {
        self.cancel_batch();
        static TRACE: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| std::env::var_os("KERNOVA_MD_TRACE").is_some());
        if self.trace.is_none() && *TRACE {
            self.trace = Some(Trace {
                start: Instant::now(),
                last: Cell::default(),
                longest: Cell::default(),
                stale: 0,
                source: Cell::default(),
            });
        }
        if let Some(t) = &self.trace {
            eprintln!(
                "md input {revision} {} queued={}",
                t.start.elapsed().as_micros(),
                u8::from(queued)
            );
        }
    }

    pub(super) fn source_paint(&self, revision: u64) {
        if let Some(t) = &self.trace
            && t.source.replace(revision) != revision
        {
            eprintln!("md source {revision} {}", t.start.elapsed().as_micros());
        }
    }

    pub(super) fn paint(&self) {
        if self.ready == 0 || self.painted.replace(self.ready) == self.ready {
            return;
        }
        if let Some(t) = &self.trace {
            let now = t.start.elapsed().as_micros();
            if let Some(last) = t.last.replace(Some(now)) {
                t.longest.set(t.longest.get().max(now - last));
            }
            eprintln!(
                "md paint {} {now} max_gap={} stale={}",
                self.ready,
                t.longest.get(),
                t.stale
            );
        }
    }

    pub(super) fn acknowledge(&mut self, source: &str) {
        // A full parse can take much longer than the visible slice. Keep
        // using its coordinates until GPUI actually installs the new text.
        if self.pending_full.as_deref() == Some(source) {
            self.expected = self.pending_full.take().unwrap();
            self.pad = self.pad.map(|p| p + (self.start - self.body));
            self.start = self.body;
            self.full = true;
            self.painted.set(0);
        }
        self.ready = if source == self.expected {
            self.sent
        } else {
            0
        };
        self.selection = None;
    }

    pub(super) fn current(&self, revision: u64) -> bool {
        self.ready == revision && self.sent == revision
    }

    pub(super) fn local(&self, at: usize) -> Option<usize> {
        let offset = at.checked_sub(self.start)?;
        let offset = offset
            + if self.pad.is_some_and(|p| offset > p) {
                PLACEHOLDER.len_utf8()
            } else {
                0
            };
        self.expected.is_char_boundary(offset).then_some(offset)
    }

    pub(super) fn offset(&self, at: usize) -> usize {
        self.start
            + match self.pad {
                Some(p) if at > p => at.saturating_sub(PLACEHOLDER.len_utf8()).max(p),
                _ => at,
            }
    }

    pub(super) fn absolute(&self, at: Range<usize>) -> Range<usize> {
        self.offset(at.start)..self.offset(at.end)
    }

    pub(super) fn visible(&self, at: Range<usize>, text: &RenderedText) -> Option<Range<usize>> {
        text.range_for_source(self.local(at.start)?..self.local(at.end)?)
    }
}

/// Only inspect the YAML prefix on the input thread. Do not mistake an
/// arbitrary working-window boundary for the end of front matter.
pub(super) fn body_offset(text: &input::Rope) -> usize {
    if text.len() < 3 || !text.try_slice(..3).is_ok_and(|s| s == "---") {
        return 0;
    }
    let mut limit = text.len().min(4096);
    loop {
        let end = text.floor_char_boundary(limit);
        let prefix = text.slice(..end).to_string();
        if end == text.len() {
            return body_start(&prefix);
        }
        if let Some(newline) = prefix.rfind('\n') {
            let complete = &prefix[..=newline];
            let at = body_start(complete);
            if at > 0
                || !complete
                    .lines()
                    .next()
                    .is_some_and(|l| l.trim_end() == "---")
                || complete
                    .lines()
                    .nth(1)
                    .is_some_and(|l| matches!(l.trim(), "" | "---" | "..."))
            {
                return at;
            }
        }
        limit = (limit * 2).min(text.len());
    }
}

/// Keep the active paragraphs responsive during a burst in a large file.
/// Prefer blank-line boundaries. A single huge line is clipped at UTF-8
/// boundaries. The authoritative full parse replaces this working window.
fn window(text: &input::Rope, body: usize, cursor: usize) -> Range<usize> {
    let at = cursor.max(body);
    let left = text.ceil_char_boundary(at.saturating_sub(RADIUS).max(body));
    let right = text.floor_char_boundary((at + RADIUS).min(text.len()));
    let start = if left == body {
        body
    } else {
        let before = text.slice(left..at).to_string();
        before.find("\n\n").map(|i| left + i + 2).unwrap_or(left)
    };
    let end = if right == text.len() {
        right
    } else {
        let after = text.slice(at..right).to_string();
        after.rfind("\n\n").map(|i| at + i).unwrap_or(right)
    };
    start..end
}

impl Markdown {
    pub(super) fn observe_preview(
        preview: &Entity<TextViewState>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Subscription {
        let mut previous = preview.read(cx).rendered_text();
        cx.observe_in(preview, w, move |this, view, w, cx| {
            let Some(md) = this.markdown.as_mut() else {
                return;
            };
            let current = view.read(cx).rendered_text();
            if previous == current {
                return;
            }
            previous = current;
            if md.preview != view && !md.advance_batch(&view, cx) {
                return;
            }
            md.frame.acknowledge(previous.source());
            if matches!(md.mode(w), Mode::Split | Mode::Write) && !md.paused {
                md.reveal(md.input.read(cx).cursor(), cx);
            }
            cx.notify();
        })
    }

    /// Return true only when swapping the finished document into view.
    fn advance_batch(&mut self, view: &Entity<TextViewState>, cx: &mut App) -> bool {
        let Some(batch) = self.frame.batch.as_mut().filter(|b| b.view == *view) else {
            return false;
        };
        let Some(source) = self.frame.pending_full.as_deref() else {
            return false;
        };
        let rendered = view.read(cx).rendered_text();
        if rendered.source().len() != batch.sent {
            return false;
        }
        if batch.sent == source.len() {
            if rendered.source() != source {
                return false;
            }
            let batch = self.frame.batch.take().unwrap();
            self.preview = batch.view;
            self._rendered = batch.observer;
            return true;
        }
        let start = batch.sent;
        batch.sent = batch_end(source, start);
        let part = &source[start..batch.sent];
        view.update(cx, |p, cx| p.push_str(part, cx));
        false
    }

    pub(super) fn location(&self) -> Location {
        Location {
            file: self.input.entity_id(),
            revision: self.frame.ready,
            start: self.frame.start,
            pad: self.frame.pad,
        }
    }

    pub(super) fn accepts(&self, location: Location) -> bool {
        self.frame.current(self.revision)
            && self.frame.painted.get() == self.revision
            && self.location() == location
    }

    /// The active slice updates every frame. A periodic index completion
    /// during a burst must not interrupt it with multi-megabyte layout.
    pub(super) fn defer_full_layout(&mut self, cx: &mut Context<Workspace>) {
        if self.input.read(cx).text().len() <= SYNC_BYTES {
            self.frame.settle = None;
            return;
        }
        let revision = self.revision;
        let id = self.input.entity_id();
        self.frame.settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(md) = &mut this.markdown
                    && md.input.entity_id() == id
                    && md.revision == revision
                {
                    md.frame.settle = None;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn complete_layout(&self) -> bool {
        self.frame.full && self.frame.current(self.revision)
    }

    pub(super) fn submit(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Workspace>) {
        if mode == Mode::Source {
            self.frame.cancel_batch();
            return;
        }
        let e = self.input.read(cx);
        let cursor = e.cursor();
        let text = e.text();
        // GPUI's synchronous limit is smaller than the threshold where
        // indexing needs throttling. Even a 10 KiB note can fall behind
        // on a stream of edits if we request a full layout for every key.
        let settled = mode == Mode::Preview
            || self.frame.settle.is_none()
                && (text.len() <= LARGE || self.indexed == self.revision);
        let frame = &mut self.frame;
        let full = settled && (text.len() < 2 * BATCH || frame.current(self.revision));
        // A steady stream of full replacements must not starve the parser.
        let in_flight = frame.sent != 0
            && frame.ready != frame.sent
            && full
            && self.preview.read(cx).is_parsing();
        let active = mode == Mode::Write || (mode == Mode::Split && self.writer.active);
        let pad = (active
            && cursor != 0
            && text.char_at(cursor).is_none_or(|c| c == '\n')
            && text
                .char_at(text.floor_char_boundary(cursor.saturating_sub(1)))
                .is_some_and(char::is_whitespace))
        .then_some(cursor);
        let same_pad = frame.pad.map(|i| i + frame.start) == pad;
        if !in_flight
            && (frame.sent != self.revision
                || full && !frame.full && frame.pending_full.is_none()
                || !same_pad
                || !full && !frame.full && frame.local(cursor.max(frame.body)).is_none())
        {
            let (start, mut source) = if full {
                let mut s = if let Some(src) = frame
                    .indexed_source
                    .as_ref()
                    .filter(|_| self.indexed == self.revision)
                {
                    src.as_ref().clone()
                } else {
                    text.to_string()
                };
                frame.body = body_start(&s);
                s.drain(..frame.body);
                (frame.body, s)
            } else {
                frame.body = body_offset(text);
                let at = window(text, frame.body, cursor);
                (at.start, text.slice(at).to_string())
            };
            // Give an empty trailing line a caret target. The sentinel is
            // display-only and never enters history, clipboard or disk.
            let pad = pad
                .and_then(|at| at.checked_sub(start))
                .filter(|&i| source.is_char_boundary(i));
            if let Some(i) = pad {
                source.insert(i, PLACEHOLDER);
            }
            if let Some(t) = &frame.trace {
                eprintln!(
                    "md submit {} {} bytes={} full={full}",
                    self.revision,
                    t.start.elapsed().as_micros(),
                    source.len()
                );
            }
            frame.cancel_batch();
            let promote = full && !frame.full && frame.current(self.revision) && same_pad;
            if promote && streamable(&source) {
                let view = cx.new(|cx| {
                    TextViewState::markdown("", cx)
                        .scrollable(true)
                        .hit_testable(true)
                });
                let observer = Self::observe_preview(&view, w, cx);
                frame.pending_full = Some(source);
                frame.batch = Some(Batch {
                    view: view.clone(),
                    observer,
                    sent: 0,
                });
                // The empty view first receives the same Markdown extensions
                // as the visible one, in particular the disabled HTML parser.
                let weak = cx.weak_entity();
                w.defer(cx, move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(md) = &mut this.markdown {
                            md.advance_batch(&view, cx);
                            cx.notify();
                        }
                    });
                });
                return;
            }
            let rendered = self.preview.update(cx, |p, cx| {
                set_visible_text(p, &frame.expected, &source, cx);
                p.rendered_text()
            });
            if promote {
                frame.pending_full = Some(source);
            } else {
                frame.pending_full = None;
                frame.start = start;
                frame.full = full;
                frame.pad = pad;
                frame.sent = self.revision;
                frame.expected = source;
                frame.painted.set(0);
            }
            frame.acknowledge(rendered.source());
            if settled && !full {
                cx.notify();
            }
        }
        if frame.current(self.revision) {
            let selected = self.input.read(cx).selected_range();
            let selected = if active && !selected.is_empty() {
                selected
            } else {
                0..0
            };
            if frame.selection.as_ref() != Some(&selected) {
                self.preview.update(cx, |p, cx| {
                    if let Some(at) = frame.visible(selected.clone(), &p.rendered_text()) {
                        let mark = RangeHighlight::new(at, cx.theme().primary.opacity(0.23));
                        let _ = p.set_range_highlights([mark], cx);
                    } else {
                        p.clear_range_highlights(cx);
                    }
                });
                frame.selection = Some(selected);
            }
        }
    }

    pub(super) fn reveal(&self, offset: usize, cx: &mut App) {
        if !self.frame.current(self.revision) {
            return;
        }
        let Some(at) = self.frame.local(offset) else {
            return;
        };
        self.preview.update(cx, |p, cx| {
            let text = p.rendered_text();
            let src = text.source();
            let Some(before) = src.get(..at) else {
                return;
            };
            let start = before.rfind('\n').map_or(0, |i| i + 1);
            let end = at + src[at..].find('\n').unwrap_or(src.len() - at);
            let target = text
                .range_for_source(start..at)
                .map(|r| r.end)
                .or_else(|| text.range_for_source(at..end).map(|r| r.start));
            if let Some(pos) = target {
                let _ = p.reveal_range(pos..pos, cx);
            }
        });
    }
}

impl Workspace {
    /// At most one running job. While it runs, the editor's current rope
    /// *is* the pending snapshot. Never queue N copies for N keystrokes.
    pub(super) fn refresh_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(md) = self.markdown.as_mut().filter(|md| md.pending.is_none()) else {
            return;
        };
        let id = md.input.entity_id();
        let large = md.input.read(cx).text().len() > LARGE && md.revision > 1;
        md.pending = Some(cx.spawn(async move |this, cx| {
            // Only full-file maintenance is rate limited. Coalesce before
            // taking the snapshot, never after rendering the active window.
            if large {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
            }
            let Ok(Some((revision, source, cursor, previous, indexed, images, folder))) = this
                .update(cx, |this, cx| {
                    let md = this
                        .markdown
                        .as_ref()
                        .filter(|md| md.input.entity_id() == id)?;
                    let e = md.input.read(cx);
                    let folder = this
                        .file
                        .as_ref()
                        .and_then(|f| f.path.parent().map(PathBuf::from));
                    Some((
                        md.revision,
                        e.text().clone(),
                        e.cursor(),
                        md.frame.indexed_source.clone(),
                        md.index.clone(),
                        md.images.clone(),
                        folder,
                    ))
                })
            else {
                return;
            };
            let (text, index, images) = cx
                .background_spawn(async move {
                    let text = source.to_string();
                    let index = previous
                        .as_ref()
                        .and_then(|old| shifted_index(&indexed, old, &text, cursor))
                        .unwrap_or_else(|| Index::parse(&text));
                    let mut resolved = HashMap::new();
                    if let Some(parent) = &folder {
                        for name in &index.images {
                            if !resolved.contains_key(name)
                                && let Some(path) = images
                                    .get(name)
                                    .cloned()
                                    .or_else(|| kernova_format::local_markdown_file(parent, name))
                            {
                                resolved.insert(name.clone(), path);
                            }
                        }
                    }
                    ((text.len() > LARGE).then_some(text), index, resolved)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(md) = this
                    .markdown
                    .as_mut()
                    .filter(|md| md.input.entity_id() == id)
                else {
                    return;
                };
                md.pending = None;
                if md.revision != revision {
                    if let Some(t) = &mut md.frame.trace {
                        t.stale += 1;
                    }
                    this.refresh_markdown(cx);
                    return;
                }
                md.index = Arc::new(index);
                md.indexed = revision;
                md.frame.indexed_source = text.map(Arc::new);
                if let Some(anchor) = md.initial_anchor.take()
                    && let Some(h) = md.index.headings.iter().find(|h| h.anchor == anchor)
                {
                    md.input
                        .update(cx, |e, cx| e.set_selected_range(h.offset..h.offset, cx));
                }
                md.images = Arc::new(images);
                md.highlight(cx);
                cx.notify();
            });
        }));
    }
}

/// Reuse an index only if the entire change is proved to be confined
/// to a single ordinary line. Even a one-byte edit to a fence, reference,
/// heading, table or indentation falls back to the document parser.
fn shifted_index(previous: &Index, old: &str, new: &str, cursor: usize) -> Option<Index> {
    let start = new.get(..cursor)?.rfind('\n').map_or(0, |i| i + 1);
    if start < previous.body || old.get(..start)? != &new[..start] {
        return None;
    }
    let old_end = old[start..].find('\n').map_or(old.len(), |n| start + n);
    let new_end = new[start..].find('\n').map_or(new.len(), |n| start + n);
    if old[old_end..] != new[new_end..]
        || previous
            .spans
            .iter()
            .any(|(r, _)| r.start <= old_end && r.end > start)
    {
        return None;
    }
    let before = &old[start..old_end];
    let after = &new[start..new_end];
    let plain = |s: &str| {
        !s.is_empty()
            && !s.starts_with(char::is_whitespace)
            && s.chars()
                .all(|c| c.is_alphanumeric() || c == ' ' || "，。！？、".contains(c))
    };
    if !plain(before) || !plain(after) {
        return None;
    }
    let delta = new_end as isize - old_end as isize;
    let shift = |offset: usize| {
        if offset > old_end {
            offset.saturating_add_signed(delta)
        } else {
            offset
        }
    };
    let mut headings = previous.headings.clone();
    for h in &mut headings {
        h.offset = shift(h.offset);
    }
    let spans = previous
        .spans
        .iter()
        .map(|(r, ink)| (shift(r.start)..shift(r.end), *ink))
        .collect();
    Some(Index {
        body: previous.body,
        headings,
        spans,
        lines: previous.lines,
        characters: previous.characters - before.chars().count() + after.chars().count(),
        tasks: previous.tasks,
        checked: previous.checked,
        images: previous.images.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::{Index, RADIUS, input, shifted_index, window};
    use gpui_kit::TestAppContext;
    #[gpui_kit::test]
    async fn a_typing_burst_at_the_end_of_a_title_needs_no_background_tick(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::AppContext as _;
        let view = cx.new(|cx| super::TextViewState::markdown("", cx));
        let mut source = String::from("# adow");
        view.update(cx, |view, cx| {
            super::set_visible_text(view, "", &source, cx);
            for _ in 0..100 {
                let old_len = source.len();
                source.push('字');
                super::set_visible_text(view, &source[..old_len], &source, cx);
                assert_eq!(view.rendered_text().source(), source);
            }
        });
    }

    #[test]
    fn batches_end_between_paragraphs_and_skip_global_definitions() {
        let source = "## 标题\n\n正文📚\n\n".repeat(44000);
        assert!(super::streamable(&source));
        let mut start = 0;
        while start < source.len() {
            let end = super::batch_end(&source, start);
            assert!(end > start && source[start..end].ends_with("\n\n"));
            start = end;
        }
        assert_eq!(start, source.len());
        let large = source.repeat(10);
        let mut at = 0;
        let mut passes = 0;
        while at < large.len() {
            let end = super::batch_end(&large, at);
            assert!(end > at && large[at..end].ends_with("\n\n"));
            at = end;
            passes += 1;
        }
        assert!((2..=8).contains(&passes));
        for global in ["[ref]: target.md", "[^1]: footnote", "[^here]"] {
            assert!(!super::streamable(&format!("{source}{global}")));
        }
        assert!(!super::streamable(&"字".repeat(300000)));
    }

    #[test]
    fn an_idle_parse_keeps_the_current_slice_editable_until_it_lands() {
        let mut frame = super::Projection {
            body: 5,
            start: 9,
            sent: 12,
            expected: "abc\u{200b}".to_string(),
            pad: Some(3),
            pending_full: Some("1\n\n abc\u{200b}".to_string()),
            ..Default::default()
        };
        frame.acknowledge("abc\u{200b}");
        frame.paint();
        assert!(frame.current(12));
        assert_eq!(frame.offset(6), 12);
        assert_eq!(frame.painted.get(), 12);
        frame.acknowledge("1\n\n abc\u{200b}");
        assert!(frame.full && frame.current(12));
        assert_eq!(frame.painted.get(), 0);
        assert_eq!(frame.offset(10), 12);
        assert_eq!(frame.local(12), Some(7));
        frame.acknowledge("abc\u{200b}");
        assert!(!frame.current(12));
    }

    #[test]
    fn body_offset_handles_short_and_long_yaml_prefixes() {
        for source in ["", "-", "--", "文", "---\n", "---\ntitle: 值\n---\n正文"] {
            assert_eq!(
                super::body_offset(&input::Rope::from(source)),
                super::body_start(source)
            );
        }
        let source = format!("---\ntitle: {}\n...\n# 正文", "长".repeat(5000));
        assert_eq!(
            super::body_offset(&input::Rope::from(source.as_str())),
            source.find('#').unwrap()
        );
    }

    #[test]
    fn incremental_and_complete_indices_agree_and_structural_edits_invalidate() {
        let text =
            "---\ntitle: a\n---\n# 章\n\n普通正文\n\n- [x] b\n\n# 章\n\n![a](b)\n\n~~~\ncode\n~~~";
        let index = Index::parse(text);
        let changed = text.replace("普通正文", "一行修改了的正文");
        let at = changed.find("修改").unwrap();
        let reused = shifted_index(&index, text, &changed, at).unwrap();
        let parsed = Index::parse(&changed);
        assert_eq!(reused.headings, parsed.headings);
        assert_eq!(reused.spans, parsed.spans);
        assert_eq!(reused.characters, parsed.characters);
        assert_eq!(reused.images, parsed.images);
        for value in ["# 章", "~~~", "[b]: /a", "    code", "- [ ] x", "一\n二"] {
            let updated = text.replace("普通正文", value);
            assert!(
                shifted_index(&index, text, &updated, text.find("普通正文").unwrap()).is_none()
            );
        }
    }

    #[test]
    fn working_window_and_save_are_bounded_and_lossless_at_all_sample_sizes() {
        use kernova_markdown::writing::Source;
        let paragraph = "# 重复标题\n\n在 Kernova 写 Markdown。🧰 变量 `x`\n\n- [ ] 复核\n\n";
        for size in [10 * 1024, 1024 * 1024, 10 * 1024 * 1024] {
            let raw = format!(
                "\u{feff}---\r\ntitle: 长文\r\n---\r\n{}",
                paragraph.repeat(size / paragraph.len())
            );
            let original = Source::new(&raw);
            let rope = input::Rope::from(original.text.as_ref());
            let body = kernova_markdown::writing::body_start(&original.text);
            for pos in [body, rope.floor_char_boundary(rope.len() / 2), rope.len()] {
                let at = window(&rope, body, pos);
                assert!(at.start <= pos && at.end >= pos && at.len() <= RADIUS * 2);
                assert!(rope.try_slice(at).is_ok());
            }
            assert_eq!(original.encode_owned(rope.to_string()), raw);
        }
    }
}
