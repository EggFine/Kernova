//! A Markdown file is a text buffer. The paginated editor is a projection
//! for print, export and document tools, never the source of a Markdown save.
mod edit;
#[cfg(test)]
mod tests;
mod view;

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
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

pub(super) const CONTEXT: &str = "MarkdownWorkspace";
type Images = Arc<HashMap<String, PathBuf>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Source,
    Split,
    Preview,
}

pub(super) struct Markdown {
    pub input: Entity<EditorState>,
    colors: input::TextDecorationCollection,
    preview: Entity<TextViewState>,
    preview_focus: FocusHandle,
    requested: Mode,
    outline: Option<bool>,
    outline_scroll: neo_ui::SmoothUniformScroll,
    active_heading: std::cell::Cell<Option<usize>>,
    wrap: bool,
    saved: Source,
    recovered: bool,
    pub dirty: bool,
    revision: u64,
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
        if self.requested == Mode::Split && w.viewport_size().width < px(800.) {
            Mode::Source
        } else {
            self.requested
        }
    }
    pub fn focus(&self, w: &mut Window, cx: &mut App) {
        if self.mode(w) == Mode::Preview {
            w.focus(&self.preview_focus, cx);
        } else {
            w.focus(&self.input.focus_handle(cx), cx);
        }
    }
    fn highlight(&self, cx: &mut App) {
        let theme = cx.theme();
        let decorations = self
            .index
            .spans
            .iter()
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
            e.replace_ranges([(edit.at, edit.value)], w, cx);
            e.set_selected_range(edit.select, cx);
        });
    }

    fn reveal(&self, offset: usize, cx: &mut App) {
        let Some(at) = offset.checked_sub(self.index.body) else {
            return;
        };
        self.preview.update(cx, |p, cx| {
            let rendered = p.rendered_text();
            let Some(before) = rendered.source().get(..at) else {
                return;
            };
            let start = before.rfind('\n').map_or(0, |i| i + 1);
            let end = at
                + rendered.source()[at..]
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .len();
            if let Some(target) = rendered.range_for_source(start..end) {
                let _ = p.reveal_range(target, cx);
            }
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
    cx.bind_keys([
        crate::shortcuts::binding(0, NewDocument, CONTEXT, cx),
        crate::shortcuts::binding(1, SaveDocument, CONTEXT, cx),
        crate::shortcuts::binding(2, SaveDocumentAs, CONTEXT, cx),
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
        let input = cx.new(|cx| {
            EditorState::new(w, cx)
                .language("markdown")
                .placeholder("用 # 加空格写标题，或直接输入正文")
                .line_number(true)
                .soft_wrap(true)
                .searchable(true)
                .default_value(saved.text.to_string())
        });
        let colors = input.update(cx, |e, cx| e.create_decorations_collection(Vec::new(), cx));
        let preview = cx.new(|cx| TextViewState::markdown("", cx).scrollable(true));
        let events = cx.subscribe_in(&input, w, |this, input, event, w, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(md) = this.markdown.as_mut().filter(|md| md.input == *input) else {
                return;
            };
            md.revision += 1;
            let buf = input.read(cx).text();
            md.dirty =
                md.recovered || buf.len() != md.saved.text.len() || buf != md.saved.text.as_ref();
            this.unsaved_edits = true;
            this.update_title(w, cx);
            this.refresh_markdown(false, cx);
            cx.notify();
        });
        let mut last = None;
        let cursor = cx.observe_in(&input, w, move |this, input, w, cx| {
            let Some(md) = &this.markdown else {
                return;
            };
            let e = input.read(cx);
            let at = e.cursor();
            if last.is_some_and(|(pos, _)| pos == at) {
                return;
            }
            let line = e.cursor_position().line;
            let moved = last.is_some_and(|(_, old)| old != line);
            last = Some((at, line));
            if moved
                && md.indexed == md.revision
                && md.mode(w) == Mode::Split
                && input.focus_handle(cx).is_focused(w)
            {
                md.reveal(at, cx);
            }
            cx.notify();
        });
        // The preview parser runs asynchronously. Follow the caret once per
        // new parse, never when the reader scrolls or selects preview text.
        let mut previous = preview.read(cx).rendered_text();
        let rendered = cx.observe_in(&preview, w, move |this, view, w, cx| {
            let Some(md) = &this.markdown else {
                return;
            };
            let current = view.read(cx).rendered_text();
            if previous == current {
                return;
            }
            previous = current;
            if md.mode(w) == Mode::Split
                && md.input.focus_handle(cx).is_focused(w)
                && md.indexed == md.revision
            {
                md.reveal(md.input.read(cx).cursor(), cx);
            }
        });
        let theme = cx.observe_global::<gpui_kit::component::Theme>(|this, cx| {
            if let Some(md) = &this.markdown {
                md.highlight(cx);
            }
        });
        self.markdown = Some(Markdown {
            input,
            colors,
            preview,
            preview_focus: cx.focus_handle(),
            requested: Mode::Split,
            outline: None,
            outline_scroll: neo_ui::SmoothUniformScroll::new(),
            active_heading: std::cell::Cell::default(),
            wrap: true,
            saved,
            dirty: recovered,
            recovered,
            revision: 1,
            indexed: 0,
            projected: if recovered { 0 } else { 1 },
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
        self.unsaved_edits = recovered;
        self.refresh_markdown(true, cx);
        self.update_title(w, cx);
        self.focus_editor(w, cx);
        cx.notify();
    }

    /// Parse a rope snapshot away from the UI thread. A slow old parse
    /// cannot overwrite a newer buffer, including after opening a new file.
    fn refresh_markdown(&mut self, immediate: bool, cx: &mut Context<Self>) {
        let Some(md) = self.markdown.as_mut() else {
            return;
        };
        let revision = md.revision;
        let source = md.input.read(cx).text().clone();
        let id = md.input.entity_id();
        let folder = self
            .file
            .as_ref()
            .and_then(|f| f.path.parent().map(PathBuf::from));
        md.pending = Some(cx.spawn(async move |this, cx| {
            if !immediate {
                cx.background_executor()
                    .timer(Duration::from_millis(125))
                    .await;
            }
            let (text, index, images) = cx
                .background_spawn(async move {
                    let text = source.to_string();
                    let index = Index::parse(&text);
                    let mut images = HashMap::new();
                    if let Some(parent) = &folder {
                        for name in &index.images {
                            if !images.contains_key(name)
                                && let Some(path) =
                                    kernova_format::local_markdown_file(parent, name)
                            {
                                images.insert(name.clone(), path);
                            }
                        }
                    }
                    (text, index, images)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(md) = &mut this.markdown else {
                    return;
                };
                if md.revision != revision || md.input.entity_id() != id {
                    return;
                }
                md.index = Arc::new(index);
                md.indexed = revision;
                if let Some(anchor) = md.initial_anchor.take()
                    && let Some(h) = md.index.headings.iter().find(|h| h.anchor == anchor)
                {
                    md.input
                        .update(cx, |e, cx| e.set_selected_range(h.offset..h.offset, cx));
                }
                md.images = Arc::new(images);
                md.preview
                    .update(cx, |p, cx| p.set_text(&text[md.index.body..], cx));
                md.highlight(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn markdown_moved(&mut self, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.revision += 1;
            self.refresh_markdown(true, cx);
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
        let doc = kernova_format::import_markdown(value.as_bytes(), folder).document;
        md.projected = md.revision;
        self.editor.update(cx, |e, cx| e.set_document(doc, cx));
    }

    pub(super) fn markdown_history(&mut self, undo: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if md.mode(w) == Mode::Preview {
            // A next-frame callback still sees the old dispatch tree.
            // Deliver this action after the source pane actually renders.
            md.pending_history = Some(undo);
            self.change_mode(Mode::Source, w, cx);
        } else {
            md.focus(w, cx);
            if undo {
                w.dispatch_action(Box::new(input::Undo), cx);
            } else {
                w.dispatch_action(Box::new(input::Redo), cx);
            }
        }
    }

    fn change_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.requested = mode;
            if mode == Mode::Split && w.viewport_size().width < px(1000.) {
                md.outline = Some(false);
            }
            md.focus(w, cx);
            if mode != Mode::Source {
                md.reveal(md.input.read(cx).cursor(), cx);
            }
            cx.notify();
        }
    }

    pub(super) fn search_source(&mut self, replace: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if md.mode(w) == Mode::Preview {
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
        let buffer = md.input.read(cx);
        let change = edit::change_in(buffer.text(), buffer.selected_range(), mark);
        md.replace(change, w, cx);
        md.focus(w, cx);
    }

    fn enter(&mut self, action: &input::Enter, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &self.markdown else {
            return;
        };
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

    pub(super) fn picture_links(
        &mut self,
        paths: &[PathBuf],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &self.markdown else {
            return;
        };
        let parent = self.file.as_ref().and_then(|f| f.path.parent());
        let mut links = Vec::new();
        for path in paths {
            let Some(relative) = parent.and_then(|p| path.strip_prefix(p).ok()) else {
                self.notify(
                    neo_ui::Toast::warning("请先保存 Markdown，再拖入同目录或子目录中的图片。"),
                    w,
                    cx,
                );
                return;
            };
            let url = relative
                .to_string_lossy()
                .replace('\\', "/")
                .replace('%', "%25")
                .replace(' ', "%20")
                .replace('#', "%23")
                .replace('?', "%3F")
                .replace(')', "%29")
                .replace('(', "%28");
            let label = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .replace(']', "\\]");
            links.push(format!("![{label}]({url})"));
        }
        let at = md.input.read(cx).selected_range();
        md.replace(Change::wrap(at, &links.join("\n\n"), "", ""), w, cx);
        if md.mode(w) == Mode::Preview {
            self.change_mode(Mode::Source, w, cx);
        } else {
            self.focus_editor(w, cx);
        }
    }

    fn toggle_task(
        &mut self,
        revision: u64,
        range: std::ops::Range<usize>,
        checked: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &self.markdown else {
            return;
        };
        if md.revision != revision || md.indexed != revision {
            return;
        }
        let at = range.start + md.index.body..range.end + md.index.body;
        let input = md.input.read(cx);
        // TextView may still be showing the previous parse even though
        // set_text has received the current revision.
        let rendered = md.preview.read(cx).rendered_text();
        let source = rendered.source();
        if input.is_composing()
            || !matches!(source.get(range), Some("[ ]" | "[x]" | "[X]"))
            || !input
                .text()
                .try_slice(md.index.body..)
                .is_ok_and(|body| body == source)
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
