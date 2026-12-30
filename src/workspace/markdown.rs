//! A Markdown file is a text buffer. The paginated editor is a projection
//! for print, export and document tools, never the source of a Markdown save.
mod attachments;
mod edit;
mod panel;
mod sync;
mod table;
mod writer;
pub(super) use attachments::Pictures;
use std::ops::Range;
use sync::Projection;
use writer::Writer;
#[cfg(test)]
mod tests;
mod view;
mod visual;

use super::{
    BrowseDocument, CloseDocument, NewDocument, OpenDocument, Print, SaveDocument, SaveDocumentAs,
    Workspace,
};
use edit::{Change, Mark};
use gpui_kit::{
    component::{
        ActiveTheme as _,
        input::{self, EditorState, InputEvent, RopeExt as _, TextDecoration},
        text::TextViewState,
    },
    *,
};
use kernova_markdown::writing::{Index, Ink, Source};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Instant};

pub(super) const CONTEXT: &str = "MarkdownWorkspace";
type Images = Arc<HashMap<String, PathBuf>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Source,
    Split,
    Preview,
    Write,
}

pub(super) struct Markdown {
    pub input: Entity<EditorState>,
    pub(super) colors: input::TextDecorationCollection,
    preview: Entity<TextViewState>,
    preview_focus: FocusHandle,
    requested: Mode,
    writer: Writer,
    panel: Option<panel::Panel>,
    frame: Projection,
    ratio: u16,
    dragging: bool,
    paused: bool,
    compact: bool,
    focus_mode: bool,
    outline: Option<bool>,
    outline_scroll: neo_ui::SmoothUniformScroll,
    active_heading: std::cell::Cell<Option<usize>>,
    wrap: bool,
    pub(super) saved: Source,
    pub(super) recovered: bool,
    pub dirty: bool,
    pub(super) revision: u64,
    indexed: u64,
    projected: u64,
    index: Arc<Index>,
    images: Images,
    _events: Subscription,
    _cursor: Subscription,
    _rendered: Subscription,
    _theme: Subscription,
    pub(super) initial_anchor: Option<String>,
    pending: Option<Task<()>>,
    pending_history: Option<bool>,
}

/// A cheap, immutable version of the buffer. Flatten and encode it on
/// the writer thread, including for recovery copies.
pub(super) struct Snapshot {
    text: input::Rope,
    saved: Source,
}

impl Snapshot {
    pub(super) fn encode(self) -> String {
        self.saved.encode_owned(self.text.to_string())
    }
}

impl Markdown {
    pub(super) fn trace_source_paint(&self) {
        self.frame.source_paint(self.revision);
    }
    pub(super) fn snapshot(&self, cx: &App) -> Snapshot {
        Snapshot {
            text: self.input.read(cx).text().clone(),
            saved: self.saved.clone(),
        }
    }

    pub(super) fn mark_saved(&mut self, saved: Source, cx: &App) {
        self.saved = saved;
        self.recovered = false;
        self.dirty = self.input.read(cx).text() != self.saved.text.as_ref();
    }

    fn mode(&self, w: &Window) -> Mode {
        if self.requested == Mode::Split && (self.compact || w.viewport_size().width < px(800.)) {
            if self.writer.active {
                Mode::Write
            } else {
                Mode::Source
            }
        } else {
            self.requested
        }
    }
    pub fn focus(&self, w: &mut Window, cx: &mut App) {
        if self.mode(w) == Mode::Preview || self.writing(w) {
            w.focus(&self.preview_focus, cx);
        } else {
            w.focus(&self.input.focus_handle(cx), cx);
        }
    }
    fn writing(&self, w: &Window) -> bool {
        self.mode(w) == Mode::Write || self.mode(w) == Mode::Split && self.writer.active
    }
    fn highlight(&self, cx: &mut App) {
        let theme = cx.theme();
        let buffer = self.input.read(cx);
        let visible = buffer.visible_row_range().map(|rows| {
            buffer
                .text()
                .line_start_offset(rows.start.saturating_sub(100))
                ..buffer.text().line_start_offset(rows.end + 100)
        });
        let decorations = self
            .index
            .spans
            .iter()
            .filter(|(r, _)| {
                buffer.text().len() <= sync::LARGE
                    || visible.as_ref().map_or(r.start < sync::LARGE, |v| {
                        r.end >= v.start && r.start <= v.end
                    })
            })
            .map(|(r, ink)| {
                let mut style = HighlightStyle::default();
                match ink {
                    Ink::Heading => {
                        style.color = Some(theme.primary);
                        style.font_weight = Some(FontWeight::BOLD);
                    }
                    Ink::Link => style.color = Some(theme.link),
                    Ink::Code => {
                        style.color = Some(theme.success);
                        style.background_color = Some(theme.muted);
                    }
                    Ink::Strong => style.font_weight = Some(FontWeight::BOLD),
                    Ink::Emphasis => style.font_style = Some(FontStyle::Italic),
                    Ink::Strike => {
                        style.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.),
                            ..Default::default()
                        })
                    }
                    Ink::Quote | Ink::Metadata => style.color = Some(theme.muted_foreground),
                    Ink::Task => {
                        style.color = Some(theme.primary);
                        style.font_weight = Some(FontWeight::BOLD);
                    }
                }
                TextDecoration {
                    range: r.clone(),
                    style,
                }
            })
            .collect();
        self.colors.set(decorations, cx);
    }

    fn replace(&self, edit: Change, w: &mut Window, cx: &mut App) {
        self.input.update(cx, |e, cx| {
            if e.is_composing() {
                return;
            }
            e.begin_undo_group();
            e.replace_ranges([(edit.at, edit.value)], w, cx);
            e.set_selected_range(edit.select, cx);
            e.end_undo_group();
        });
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let key = |mac, other| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    view::bind_keys(cx);
    crate::shortcuts::register(cx, |cx| {
        cx.bind_keys([
            crate::shortcuts::binding(0, NewDocument, CONTEXT, cx),
            crate::shortcuts::binding(1, SaveDocument, CONTEXT, cx),
            crate::shortcuts::binding(2, SaveDocumentAs, CONTEXT, cx),
        ]);
    });
    cx.bind_keys([
        KeyBinding::new(key("cmd-o", "ctrl-o"), OpenDocument, Some(CONTEXT)),
        KeyBinding::new(key("cmd-p", "ctrl-p"), Print, Some(CONTEXT)),
        KeyBinding::new(key("cmd-w", "ctrl-w"), CloseDocument, Some(CONTEXT)),
        KeyBinding::new(
            key("cmd-shift-o", "ctrl-f12"),
            BrowseDocument,
            Some(CONTEXT),
        ),
        KeyBinding::new("ctrl-f4", CloseDocument, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-s", SaveDocumentAs, Some(CONTEXT)),
        KeyBinding::new("shift-f12", SaveDocument, Some(CONTEXT)),
    ]);
}

pub(crate) fn open_new(cx: &mut App) {
    let task = super::open_window(cx);
    cx.spawn(async move |cx| {
        let (handle, workspace) = task.await?;
        handle.update(cx, |_, w, cx| {
            workspace.update(cx, |this, cx| {
                this.start_markdown(Source::new(""), false, w, cx);
            })
        })
    })
    .detach_and_log_err(cx);
}

impl Workspace {
    pub(super) fn modified(&self, cx: &App) -> bool {
        self.markdown
            .as_ref()
            .map_or_else(|| self.editor.read(cx).is_modified(), |md| md.dirty)
    }

    pub(super) fn start_markdown(
        &mut self,
        saved: Source,
        recovered: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project = Some(super::text::Project::new(w, cx));
        let raw = self.text.as_ref();
        let input = cx.new(|cx| {
            EditorState::new(w, cx)
                .language(raw.map_or("markdown", |t| t.grammar()))
                .folding(raw.is_some())
                .match_brackets(raw.is_some())
                .indent_guides(raw.is_some())
                .placeholder(if raw.is_some() {
                    "输入文本"
                } else {
                    "用 # 加空格写标题，或直接输入正文"
                })
                .line_number(true)
                .soft_wrap(raw.is_none_or(|t| t.wrap))
                .searchable(true)
                .default_value(saved.text.to_string())
        });
        let colors = input.update(cx, |e, cx| e.create_decorations_collection(Vec::new(), cx));
        let preview = cx.new(|cx| {
            TextViewState::markdown("", cx)
                .scrollable(true)
                .hit_testable(true)
        });
        let prefs = crate::state::current(cx);
        let requested = match prefs.markdown_mode.as_deref() {
            _ if raw.is_some() => Mode::Source,
            Some("write") => Mode::Write,
            Some("preview") => Mode::Preview,
            Some("source") => Mode::Source,
            Some("split") => Mode::Split,
            _ if saved.text.is_empty() => Mode::Write,
            _ => Mode::Split,
        };
        let events = cx.subscribe_in(&input, w, |this, input, event, w, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(md) = this.markdown.as_mut().filter(|md| md.input == *input) else {
                return;
            };
            md.revision += 1;
            md.frame.input(md.revision, md.pending.is_some());
            if this.text.is_none() {
                md.defer_full_layout(cx);
            }
            md.paused = false;
            md.writer.composing = None;
            let buf = input.read(cx).text();
            md.dirty =
                md.recovered || buf.len() != md.saved.text.len() || buf != md.saved.text.as_ref();
            this.unsaved_edits = true;
            this.project_input_changed();
            if this.text.is_some() {
                this.text_changed(w, cx)
            } else {
                this.refresh_markdown(cx)
            }
            this.update_title(w, cx);
            cx.notify();
        });
        let mut last = None;
        let cursor = cx.observe_in(&input, w, move |this, input, w, cx| {
            let Some(md) = this.markdown.as_mut().filter(|md| md.input == input) else {
                return;
            };
            if input.focus_handle(cx).is_focused(w) && md.writer.active {
                md.writer.deactivate();
                cx.notify();
            }
            let e = input.read(cx);
            let large = e.text().len() > sync::LARGE;
            let key = (e.cursor(), e.selected_range(), e.visible_row_range());
            if last.as_ref() == Some(&key) {
                return;
            }
            let moved = last.as_ref().is_none_or(|(at, _, _)| *at != key.0);
            let scrolled = last.as_ref().is_some_and(|(_, _, rows)| rows != &key.2);
            if let Some(t) = &mut this.text {
                t.source_selection(&key.1);
                last = Some(key);
                cx.notify();
                return;
            }
            last = Some(key);
            if scrolled && !moved && !md.paused && md.mode(w) == Mode::Split && !md.writer.active {
                let bounds = e.input_bounds();
                let (at, _) = e.index_for_mouse_position(bounds.center());
                md.reveal(at, cx);
            } else if moved && !md.paused && md.mode(w) != Mode::Source {
                md.reveal(e.cursor(), cx);
            }
            if !moved && md.indexed == md.revision && large {
                md.highlight(cx);
            }
            cx.notify();
        });
        let rendered = Markdown::observe_preview(&preview, w, cx);
        let theme = cx.observe_global::<gpui_kit::component::Theme>(|this, cx| {
            if this.text.is_some() {
                this.text_highlights(cx)
            } else if let Some(md) = &this.markdown {
                md.highlight(cx);
            }
        });
        self.markdown = Some(Markdown {
            input,
            colors,
            preview,
            preview_focus: cx.focus_handle(),
            requested,
            writer: Writer {
                active: requested == Mode::Write,
                ..Default::default()
            },
            frame: Projection::default(),
            panel: None,
            compact: false,
            focus_mode: false,
            ratio: prefs.markdown_split.unwrap_or(500).clamp(200, 800),
            dragging: false,
            paused: false,
            outline: prefs.markdown_outline,
            outline_scroll: neo_ui::SmoothUniformScroll::new(),
            active_heading: std::cell::Cell::default(),
            wrap: true,
            saved,
            dirty: recovered,
            recovered,
            revision: 1,
            indexed: 0,
            projected: if recovered || self.text.is_some() {
                0
            } else {
                1
            },
            index: Arc::default(),
            images: Arc::default(),
            _events: events,
            _cursor: cursor,
            _rendered: rendered,
            _theme: theme,
            initial_anchor: None,
            pending: None,
            pending_history: None,
        });
        if requested == Mode::Write {
            self.markdown.as_ref().unwrap().ensure_body(cx);
        }
        self.unsaved_edits = recovered;
        if self.text.is_some() {
            self.text_changed(w, cx)
        } else {
            self.refresh_markdown(cx)
        }
        self.update_title(w, cx);
        self.focus_editor(w, cx);
        cx.notify();
    }

    pub(super) fn markdown_moved(&mut self, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.revision += 1;
            md.images = Arc::default();
            md.defer_full_layout(cx);
            self.refresh_markdown(cx);
        }
    }

    /// Only rebuild the paginated document for a consumer that needs it.
    /// Re-reading every linked picture on each keystroke is expensive and
    /// export immediately after typing must see the current source.
    pub(super) fn project_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if md.revision == md.projected {
            return;
        }
        let value = md.input.read(cx).value();
        let folder = self.file.as_ref().and_then(|file| file.path.parent());
        let doc = if self.text.is_some() {
            // Print source literally. A link in a configuration value must
            // never trigger Markdown attachment resolution.
            crate::output::literal_document(&value)
        } else {
            kernova_format::import_markdown(value.as_bytes(), folder).document
        };
        md.projected = md.revision;
        self.editor.update(cx, |e, cx| e.set_document(doc, cx));
    }

    pub(super) fn markdown_history(&mut self, undo: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if md.writer.composing.take().is_some() {
            cx.notify();
            return;
        }
        if md.mode(w) == Mode::Preview {
            md.pending_history = Some(undo);
            self.change_mode(Mode::Source, w, cx);
        } else {
            md.focus(w, cx);
            let handle = md.input.focus_handle(cx);
            w.defer(cx, move |w, cx| {
                if undo {
                    handle.dispatch_action(&input::Undo, w, cx);
                } else {
                    handle.dispatch_action(&input::Redo, w, cx);
                }
            });
        }
    }

    fn change_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.requested = mode;
            md.paused = false;
            if mode != Mode::Split {
                md.writer.deactivate();
                md.writer.active = mode == Mode::Write;
            }
            if md.writing(w) {
                md.ensure_body(cx);
            }
            md.focus(w, cx);
            if mode != Mode::Source {
                md.reveal(md.input.read(cx).cursor(), cx);
            }
            let name = match mode {
                Mode::Source => "source",
                Mode::Split => "split",
                Mode::Write => "write",
                Mode::Preview => "preview",
            };
            crate::state::update(cx, |s| s.markdown_mode = Some(name.into()));
            cx.notify();
        }
    }

    pub(super) fn search_source(&mut self, replace: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        md.panel = None;
        md.writer.deactivate();
        if matches!(md.mode(w), Mode::Preview | Mode::Write) {
            md.requested = Mode::Source;
        }
        md.focus(w, cx);
        md.input.update(cx, |e, cx| e.open_search(replace, cx));
        cx.notify();
    }

    fn mark(&mut self, mark: Mark, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &self.markdown else {
            return;
        };
        if md.mode(w) == Mode::Preview {
            return;
        }
        if md.writer.composing.is_some() {
            return;
        }
        if md.writing(w) && matches!(mark, Mark::Link | Mark::Picture) {
            self.link_form(mark == Mark::Picture, w, cx);
            return;
        }
        let buffer = md.input.read(cx);
        let change = edit::change_in(buffer.text(), buffer.selected_range(), mark);
        md.replace(change, w, cx);
        md.focus(w, cx);
    }

    fn enter(&mut self, action: &input::Enter, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &self.markdown else {
            return;
        };
        if let Some(panel) = &md.panel
            && panel.focused(w, cx)
            && !matches!(panel, panel::Panel::Source { .. })
        {
            self.apply_panel(w, cx);
            cx.stop_propagation();
            return;
        }
        let e = md.input.read(cx);
        if action.secondary
            || action.shift
            || md.mode(w) == Mode::Preview
            || !md.input.focus_handle(cx).is_focused(w)
            || e.is_composing()
            || !e.selected_range().is_empty()
            || e.selections().len() != 1
        {
            return;
        }
        let row = e.cursor_position().line as usize;
        if e.cursor() != e.text().line_end_offset(row) {
            return;
        }
        let line = e.text().slice_line(row).to_string();
        if let Some(edit) = edit::continuation(&line, e.cursor(), |offset| {
            if md.revision == md.indexed {
                md.index.literal_at(offset)
            } else {
                Index::source_literal_at(&e.value(), offset)
            }
        }) {
            md.replace(edit, w, cx);
            cx.stop_propagation();
        }
    }

    fn toggle_task(
        &mut self,
        location: sync::Location,
        range: std::ops::Range<usize>,
        checked: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &self.markdown else {
            return;
        };
        if !md.accepts(location) {
            return;
        }
        let at = md.frame.absolute(range.clone());
        let input = md.input.read(cx);
        // TextView may still be showing the previous parse even though
        // set_text has received the current revision.
        let rendered = md.preview.read(cx).rendered_text();
        let source = rendered.source();
        if at.end > input.text().len()
            || input.is_composing()
            || !matches!(source.get(range.clone()), Some("[ ]" | "[x]" | "[X]"))
            || !input
                .text()
                .try_slice(at.clone())
                .is_ok_and(|text| text == source[range])
        {
            return;
        }
        let select = input.selected_range();
        md.replace(
            Change {
                at,
                value: if checked { "[x]" } else { "[ ]" }.to_string(),
                select,
            },
            w,
            cx,
        );
    }
}
