//! Plain text, configuration files and datasets share the Markdown source
//! buffer, history, conflict check and recovery lifecycle. Never turn these
//! files into a paginated document to save them.
mod commands;
mod project;
mod split;
mod structure;
mod view;
pub(super) use project::Project;
mod data;
pub(super) use view::bind_keys;

use super::{FileInfo, Workspace, markdown};
use gpui_kit::{
    component::input::{EditorState, InputState, Rope},
    *,
};
use kernova_format::{FileStamp, Format, FormatError, Saved};
use kernova_markdown::writing::Source;
use kernova_text::{Encoding, Ending, Language, Original, Page};
use neo_ui::Toast;
use std::{
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) enum Loaded {
    Office(Box<kernova_format::OpenedDocument>),
    Raw(Box<Raw>),
}
pub(super) struct Raw {
    original: Original,
    stamp: Option<FileStamp>,
    page: Option<Page>,
    language: Language,
    schema: Option<serde_json::Value>,
}
pub(super) fn load(
    path: &Path,
    force: bool,
    enc: Option<Encoding>,
    offset: u64,
) -> anyhow::Result<Loaded> {
    let prefs = kernova_text::preferences(path);
    let language = prefs.language.unwrap_or_else(|| Language::detect(path));
    let raw = |original, stamp, page| {
        Ok(Loaded::Raw(Box::new(Raw {
            original,
            stamp,
            page,
            language,
            schema: prefs.schema,
        })))
    };
    if force || kernova_text::raw_candidate(path) {
        if kernova_text::needs_pages(path)? {
            let (original, page) = kernova_text::page(path, offset, enc)?;
            return raw(original, None, Some(page));
        }
        let (stamp, bytes) = FileStamp::read(path)?;
        if !force
            && language == Language::Markdown
            && Format::from_path(path) == Some(Format::Markdown)
            && std::str::from_utf8(&bytes).is_ok_and(|text| !kernova_text::binary(text))
        {
            let opened = kernova_format::open_snapshot_for_editing(path, stamp, bytes)?;
            return Ok(Loaded::Office(Box::new(opened)));
        }
        return raw(Original::read(&bytes, enc), Some(stamp), None);
    }
    Ok(Loaded::Office(Box::new(kernova_format::open_for_editing(
        path,
    )?)))
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Draft {
    language: Language,
    original: Original,
    encoding: Encoding,
    ending: Option<Ending>,
    text: String,
}
pub(super) struct Snapshot {
    language: Language,
    original: Arc<Original>,
    encoding: Encoding,
    ending: Option<Ending>,
    text: Rope,
}
pub(super) struct Baseline {
    original: Original,
    ending: Option<Ending>,
}
impl Snapshot {
    pub(super) fn recovery(self) -> io::Result<String> {
        serde_json::to_string(&Draft {
            language: self.language,
            original: Arc::unwrap_or_clone(self.original),
            encoding: self.encoding,
            ending: self.ending,
            text: self.text.to_string(),
        })
        .map_err(io::Error::other)
    }
    pub(super) fn write(
        self,
        path: &Path,
        known: Option<&FileStamp>,
    ) -> Result<(Saved, Baseline), FormatError> {
        // Saving a raw buffer with an Office suffix would make the next
        // open route plain bytes to a binary importer.
        let protected = |p: &Path| {
            kernova_format::FileKind::from_path(p).is_some()
                && !matches!(Language::detect(p), Language::Csv | Language::Markdown)
        };
        if protected(path)
            || (path.is_symlink() && path.canonicalize().is_ok_and(|p| protected(&p)))
        {
            return Err(io::Error::other("请使用文本文件名。要生成办公文件，请导出副本").into());
        }
        let text = self.text.to_string();
        let data = self
            .original
            .bytes(&text, self.encoding, self.ending)
            .map_err(io::Error::other)?;
        let original = Original::read(&data, Some(self.encoding));
        if original.text != text || original.warning.is_some() {
            return Err(io::Error::other("无法无损保存，请检查编码或控制字符").into());
        }
        let saved = kernova_format::save_source_bytes_checked(path, &data, known)?;
        Ok((
            saved,
            Baseline {
                original,
                ending: self.ending,
            },
        ))
    }
}
struct Conversion {
    source: Rope,
    encoding: Encoding,
    ending: Option<Ending>,
}
pub(super) struct Session {
    original: Arc<Original>,
    language: Language,
    encoding: Encoding,
    ending: Option<Ending>,
    follow: Option<Task<()>>,
    conversions: Vec<Conversion>,
    undone: Vec<Conversion>,
    page: Option<Page>,
    previous_pages: Vec<u64>,
    pub(super) wrap: bool,
    whitespace: bool,
    query: Entity<InputState>,
    value: Entity<InputState>,
    panel: Option<Panel>,
    tools: structure::Tools,
    commands: commands::Commands,
    data: data::Data,
    _query: Subscription,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Jump,
    Outline,
    Preview,
    Data,
    Filter,
}

impl Panel {
    fn query_hint(self) -> &'static str {
        match self {
            Self::Jump | Self::Outline => "输入关键词、行:列或完整路径",
            Self::Data => "输入关键词，或用 2:上海 筛选第 2 列",
            Self::Filter => "输入要查找的文字",
            Self::Preview => "",
        }
    }
}

impl Session {
    fn set_panel(&mut self, panel: Option<Panel>, w: &mut Window, cx: &mut App) {
        if self.panel != panel {
            self.panel = panel;
            if let Some(p) = panel {
                self.query
                    .update(cx, |q, cx| q.set_placeholder(p.query_hint(), w, cx));
            }
        }
    }

    fn new(
        original: Original,
        language: Language,
        page: Option<Page>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(w, cx).placeholder(Panel::Outline.query_hint()));
        let sub = cx.subscribe_in(&query, w, |s, _, event, w, cx| {
            use gpui_kit::component::input::InputEvent;
            if matches!(event, InputEvent::Change)
                && let Some(t) = &mut s.text
            {
                t.data.query_changed(&t.query.read(cx).value());
            }
            if matches!(event, InputEvent::PressEnter { .. })
                && s.text
                    .as_ref()
                    .is_some_and(|t| matches!(t.panel, Some(Panel::Jump | Panel::Outline)))
            {
                s.jump_text(w, cx)
            }
            cx.notify();
        });
        // Rewrapping millions of bytes on every keystroke can block the editor.
        // Keep wrapping available in the toolbar regardless of the initial mode.
        let wrap = original.text.len() <= 4 * 1024 * 1024;
        Self {
            follow: None,
            conversions: Vec::new(),
            undone: Vec::new(),
            language,
            encoding: original.encoding,
            ending: None,
            original: Arc::new(original),
            page,
            previous_pages: vec![],
            query,
            _query: sub,
            tools: structure::Tools::default(),
            commands: Default::default(),
            data: Default::default(),
            value: cx.new(|cx| InputState::new(w, cx).placeholder("替换值")),
            panel: language.structured().then_some(Panel::Outline),
            wrap,
            whitespace: false,
        }
    }
    pub(super) fn name(&self) -> String {
        format!("未命名.{}", self.language.extension())
    }
    pub(super) fn grammar(&self) -> &'static str {
        if self.original.text.len() > 1024 * 1024 || self.readonly() {
            "plain"
        } else {
            self.language.grammar()
        }
    }
    pub(super) fn readonly(&self) -> bool {
        self.original.warning.is_some()
    }
    pub(super) fn snapshot(&self, md: &markdown::Markdown, cx: &App) -> Snapshot {
        Snapshot {
            language: self.language,
            original: self.original.clone(),
            encoding: self.encoding,
            ending: self.ending,
            text: md.input.read(cx).text().clone(),
        }
    }
}
pub(crate) fn open_new(cx: &mut App) {
    let task = super::open_window(cx);
    cx.spawn(async move |cx| {
        let (handle, workspace) = task.await?;
        handle.update(cx, |_, w, cx| {
            workspace.update(cx, |this, cx| {
                let session = Session::new(Original::read(&[], None), Language::Text, None, w, cx);
                this.begin_text(session, None, w, cx);
            })
        })
    })
    .detach_and_log_err(cx)
}

impl Workspace {
    pub(super) fn private_text(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| kernova_text::sensitive(&f.path))
            || self
                .text
                .as_ref()
                .is_some_and(|t| t.language == Language::Env)
    }
    fn begin_text(
        &mut self,
        t: Session,
        recovered: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut src = Source::new("");
        src.text = recovered
            .as_ref()
            .unwrap_or(&t.original.text)
            .as_str()
            .into();
        self.text = Some(t);
        self.start_markdown(src, recovered.is_some(), w, cx);
    }
    pub(super) fn accept_text(
        &mut self,
        path: PathBuf,
        raw: Raw,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.document_replaced(cx);
        self.editor.update(cx, |e, cx| {
            e.set_document(kernova_document::Document::new(), cx)
        });
        self.remember_recent(&path, cx);
        self.file = Some(FileInfo {
            path,
            format: Format::Text,
            dropped: Vec::new(),
            stamp: raw.stamp,
        });
        let mut session = Session::new(raw.original, raw.language, raw.page, w, cx);
        session.tools.schema = raw.schema.map(Arc::new);
        self.begin_text(session, None, w, cx);
        if self.private_text() {
            self.notify(crate::state::private_notice(), w, cx);
        }
    }
    pub(super) fn restore_text(&mut self, d: Draft, w: &mut Window, cx: &mut Context<Self>) {
        // A crash copy must not overwrite a newer disk revision by default.
        self.file = None;
        let mut t = Session::new(d.original, d.language, None, w, cx);
        t.encoding = d.encoding;
        t.ending = d.ending;
        self.begin_text(t, Some(d.text), w, cx);
    }
    pub(super) fn text_saved(&mut self, base: Baseline, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.project
            && p.split.as_ref().is_some_and(|s| s.disk.is_some())
        {
            p.split = None;
        }
        if let (Some(t), Some(md)) = (&mut self.text, &mut self.markdown) {
            let mut source = Source::new("");
            source.text = base.original.text.as_str().into();
            md.mark_saved(source, cx);
            t.conversions.clear();
            t.undone.clear();
            t.original = Arc::new(base.original);
            if base.ending == t.ending {
                t.ending = None
            }
            md.dirty |= t.encoding != t.original.encoding || t.ending.is_some();
            self.unsaved_edits = true;
        }
    }
    pub(super) fn text_changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &mut self.markdown) else {
            return;
        };
        md.dirty |= t.encoding != t.original.encoding || t.ending.is_some();
        if md.dirty {
            t.follow = None
        }
        t.undone.clear();
        t.data.invalidate();
        if t.panel == Some(Panel::Data) && md.input.read(cx).text().len() <= kernova_text::MAX_LINE
        {
            self.refresh_grid(true, w, cx)
        }
        self.index_text(cx);
        cx.notify();
    }
    fn reload_text(
        &mut self,
        enc: Option<Encoding>,
        at: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.modified(cx) {
            self.notify(
                Toast::warning("请先保存更改或另存副本，再重新读取文件"),
                w,
                cx,
            );
            return;
        }
        let Some(path) = self.file.as_ref().map(|f| f.path.clone()) else {
            return;
        };
        let Some(md) = self.markdown.as_ref() else {
            return;
        };
        let identity = (md.input.clone(), md.revision);
        self.busy = true;
        let task = cx.background_spawn(async move { (load(&path, true, enc, at), path) });
        cx.spawn_in(w, async move |this, cx| {
            let (result, path) = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy = false;
                if this.modified(cx)
                    || !this
                        .markdown
                        .as_ref()
                        .is_some_and(|md| md.input == identity.0 && md.revision == identity.1)
                {
                    return;
                }
                match result {
                    Ok(Loaded::Raw(raw)) => {
                        // Page navigation belongs to the same read-only document.
                        // Keep the results and their filter so a second hit can be opened.
                        if raw.page.is_some()
                            && let Some(t) = &mut this.text
                            && t.page.is_some()
                            && enc == Some(t.encoding)
                        {
                            t.original = Arc::new(raw.original);
                            let previous = t.page.unwrap();
                            if at == previous.end {
                                t.previous_pages.push(previous.start);
                            } else if t.previous_pages.last() == Some(&at) {
                                t.previous_pages.pop();
                            } else {
                                t.previous_pages.clear();
                            }
                            t.page = raw.page;
                            let data = std::mem::take(&mut t.data);
                            let old_project = this.project.take();
                            let session = this.text.take().unwrap();
                            this.begin_text(session, None, w, cx);
                            this.project = old_project;
                            if let Some(t) = &mut this.text {
                                t.data = data;
                            }
                        } else {
                            this.accept_text(path, *raw, w, cx)
                        }
                    }
                    Err(e) => this.notify(Toast::error(e.to_string()), w, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }
    pub(super) fn select_text(&self, r: Range<usize>, w: &mut Window, cx: &mut App) {
        if let Some(md) = &self.markdown {
            let input = md.input.read(cx);
            if r.end > input.text().len() {
                return;
            }
            md.input.update(cx, |e, cx| {
                e.set_selected_range(r, cx);
            });
            w.focus(&md.input.focus_handle(cx), cx);
        }
    }
    fn edit_text(&self, edits: Vec<(Range<usize>, String)>, w: &mut Window, cx: &mut App) {
        if self.text.as_ref().is_some_and(Session::readonly) || edits.is_empty() {
            return;
        }
        if let Some(md) = &self.markdown {
            md.input.update(cx, |e, cx| {
                if e.is_composing() {
                    return;
                }
                e.begin_undo_group();
                e.replace_ranges(edits, w, cx);
                e.end_undo_group();
            });
            w.focus(&md.input.focus_handle(cx), cx);
        }
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn open_raw(path: PathBuf, cx: &mut App) {
    let task = super::open_window(cx);
    let read = cx.background_spawn(async move { (load(&path, true, None, 0), path) });
    cx.spawn(async move |cx| {
        let (handle, view) = task.await?;
        let (raw, path) = read.await;
        handle.update(cx, |_, w, cx| {
            view.update(cx, |this, cx| match raw {
                Ok(Loaded::Raw(raw)) => this.accept_text(path, *raw, w, cx),
                Err(e) => this.notify(Toast::error(e.to_string()), w, cx),
                _ => {}
            })
        })
    })
    .detach_and_log_err(cx)
}
