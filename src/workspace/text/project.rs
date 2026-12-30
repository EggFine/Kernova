use super::{
    split::Split,
    view::{button, command},
    *,
};
use anyhow::{Context as _, ensure};
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
};
use kernova_text::{
    notes::{self, Note},
    search::{self, Batch, Mode, Proposal, Query},
};
use neo_ui::{DropdownMenu as _, Input};
use std::{
    collections::BTreeMap,
    fs,
    sync::atomic::{AtomicBool, Ordering},
};
mod library;
#[derive(Default)]
struct Open(Vec<WeakEntity<Workspace>>);
impl Global for Open {}
type Buffers = BTreeMap<PathBuf, Entity<EditorState>>;
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Page {
    #[default]
    Hidden,
    Search,
    Notes,
    Fields,
}
#[derive(Default)]
pub(in crate::workspace) struct Project {
    page: Page,
    root: Option<PathBuf>,
    handle: Option<AnyWindowHandle>,
    absolute: std::cell::RefCell<Option<(PathBuf, PathBuf)>>,
    fields: Option<[Entity<InputState>; 3]>,
    query: Query,
    preview: Option<(Query, bool)>,
    token: Option<Arc<AtomicBool>>,
    batch: Batch,
    undo: Batch,
    committing: bool,
    movement: Option<(PathBuf, PathBuf, FileStamp)>,
    undo_move: Option<(PathBuf, PathBuf, FileStamp)>,
    notes: Vec<Note>,
    status: String,
    regions: Vec<library::Section>,
    selection: Option<(usize, usize, u64)>,
    pub(super) split: Option<Split>,
    _subs: Vec<Subscription>,
}
impl Drop for Project {
    fn drop(&mut self) {
        self.cancel()
    }
}
impl Project {
    pub(in crate::workspace) fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let weak = cx.weak_entity();
        if !cx.has_global::<Open>() {
            cx.set_global(Open::default())
        }
        let open = &mut cx.global_mut::<Open>().0;
        open.retain(|e| e != &weak && e.upgrade().is_some());
        open.push(weak);
        let fields = [
            "搜索文字或旧相对路径",
            "替换为或新相对路径",
            "*.txt;*.yaml;!vendor/**",
        ]
        .map(|label| cx.new(|cx| InputState::new(w, cx).placeholder(label)));
        let subs = fields
            .iter()
            .map(|f| {
                cx.observe(f, |s, _, cx| {
                    if let Some(p) = &mut s.project {
                        p.invalidate_preview(cx);
                    }
                    cx.notify()
                })
            })
            .collect();
        let mut project = Self::default();
        project.handle = Some(w.window_handle());
        project.fields = Some(fields);
        project._subs = subs;
        project
    }
    fn fields(&self) -> &[Entity<InputState>; 3] {
        self.fields.as_ref().unwrap()
    }
    fn draft(&self, cx: &App) -> Query {
        let [pattern, replacement, filter] = self
            .fields()
            .each_ref()
            .map(|e| e.read(cx).value().to_string());
        Query {
            pattern,
            replacement,
            filter,
            ..self.query.clone()
        }
    }
    fn invalidate_preview(&mut self, cx: &App) {
        if !self.committing
            && self
                .preview
                .as_ref()
                .is_some_and(|(q, wiki)| *q != self.draft(cx) || *wiki != self.wiki(cx))
        {
            if self.page == Page::Search {
                self.cancel();
            }
            self.preview = None;
            self.batch = Batch::default();
            self.movement = None;
            self.status = "条件已更改，请重新预览".into();
        }
    }
    fn cancel(&mut self) {
        if let Some(t) = self.token.take() {
            t.store(true, Ordering::Relaxed)
        }
    }
    fn token(&mut self) -> Arc<AtomicBool> {
        self.cancel();
        let token = Arc::new(AtomicBool::new(false));
        self.token = Some(token.clone());
        self.status = "正在读取…".into();
        token
    }
    fn accept(&mut self, t: &Arc<AtomicBool>) -> bool {
        if self.token.as_ref().is_some_and(|p| Arc::ptr_eq(p, t)) {
            self.token = None;
            self.status.clear();
            true
        } else {
            false
        }
    }
    fn wiki(&self, cx: &App) -> bool {
        self.root
            .as_ref()
            .is_some_and(|r| crate::state::current(cx).wiki_libraries.contains(r))
    }
}
// Before per-file modes were stored, a CSV could only enter a text
// session by being explicitly opened in the source editor.
fn raw_session_path(path: &Path, raw: &[PathBuf]) -> bool {
    Language::detect(path) == Language::Csv || raw.iter().any(|p| p == path)
}
fn canonical(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}
impl Workspace {
    pub(in crate::workspace) fn project_input_changed(&mut self) {
        if let Some(p) = &mut self.project {
            p.selection = None;
            p.regions.clear();
            if p.page == Page::Fields {
                p.status = "原文已改变，请刷新属性".into()
            }
        }
    }
    pub(super) fn buffers(&self, cx: &Context<Self>) -> Buffers {
        let mut result = Buffers::new();
        let Some(open) = cx.try_global::<Open>() else {
            return result;
        };
        for e in open.0.iter().filter_map(|e| e.upgrade()) {
            let s = if e == cx.entity() { self } else { e.read(cx) };
            if !s.private_text()
                && !s.text.as_ref().is_some_and(Session::readonly)
                && let (Some(project), Some(md)) = (&s.project, &s.markdown)
            {
                let key = if let Some(f) = &s.file {
                    let mut cache = project.absolute.borrow_mut();
                    if cache.as_ref().is_none_or(|(path, _)| path != &f.path) {
                        *cache = Some((f.path.clone(), canonical(&f.path)))
                    }
                    cache.as_ref().unwrap().1.clone()
                } else {
                    PathBuf::from(format!("{}（{:?}）", s.display_name(), e.entity_id()))
                };
                result.insert(key, md.input.clone());
            }
        }
        result
    }
    pub(in crate::workspace) fn choose_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("打开文件夹或笔记库".into()),
        });
        let input = self.markdown.as_ref().map(|m| m.input.clone());
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(root) = paths.first() else { return };
            let _ = this.update_in(cx, |s, w, cx| {
                if s.markdown.as_ref().map(|m| m.input.clone()) != input {
                    return;
                }
                if kernova_text::sensitive(root) {
                    return s.notify(Toast::warning("敏感目录不参与索引"), w, cx);
                }
                if let Some(p) = &mut s.project {
                    if p.committing {
                        return;
                    }
                    p.cancel();
                    p.root = Some(canonical(root));
                    p.batch = Batch::default();
                    p.movement = None;
                    if s.text.is_none() {
                        s.scan_notes(cx)
                    } else {
                        p.page = Page::Search;
                        w.focus(&p.fields()[0].focus_handle(cx), cx)
                    }
                    cx.notify()
                }
            });
        })
        .detach()
    }
    fn search_project(&mut self, folder: bool, rename: bool, cx: &mut Context<Self>) {
        let buffers = self.buffers(cx);
        let Some(p) = &mut self.project else { return };
        if p.committing {
            return;
        }
        let q = p.draft(cx);
        let root = p.root.clone();
        if folder && root.is_none() {
            p.status = "请先选择文件夹".into();
            cx.notify();
            return;
        }
        let opened = buffers
            .into_iter()
            .map(|(path, e)| (path, e.read(cx).text().clone()))
            .collect::<Vec<_>>();
        let token = p.token();
        let cancel = token.clone();
        let wiki = p.wiki(cx);
        p.preview = Some((q.clone(), wiki));
        p.batch = Batch::default();
        p.movement = None;
        p.page = Page::Search;
        cx.notify();
        let task = cx.background_spawn(async move {
            let opened = opened
                .into_iter()
                .map(|(path, s)| (path, s.to_string()))
                .collect();
            if rename {
                let root = root.context("请选择文件夹")?;
                let from = notes::resolve(&root, &root, &q.pattern).context("旧路径无效")?;
                let to = notes::resolve(&root, &root, &q.replacement).context("目标路径无效")?;
                let stamp = FileStamp::of(&from).context("无法复核原文件")?;
                let plan = notes::move_plan(&root, &from, &to, &opened, wiki, &cancel)?;
                Ok::<_, anyhow::Error>((plan, Some((from, to, stamp))))
            } else {
                let batch = if folder {
                    search::search(root.as_deref(), &opened, &q, &cancel)?
                } else {
                    search::search_opened(root.as_deref(), &opened, &q, &cancel)?
                };
                Ok((batch, None))
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let Some(p) = s.project.as_mut().filter(|p| p.token.is_some()) else {
                    return;
                };
                if !p.accept(&token) {
                    return;
                }
                match result {
                    Ok((batch, movement)) => {
                        p.status = format!(
                            "{} 个文件中有 {} 处匹配",
                            batch.files.len(),
                            batch.files.iter().map(|f| f.count).sum::<usize>()
                        );
                        p.batch = batch;
                        p.movement = movement;
                    }
                    Err(e) => p.status = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn replace_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(md)) = (&mut self.project, &self.markdown) else {
            return;
        };
        let [pat, repl, _] = p
            .fields()
            .each_ref()
            .map(|e| e.read(cx).value().to_string());
        let q = Query {
            pattern: pat,
            replacement: repl,
            ..p.query.clone()
        };
        let e = md.input.read(cx);
        let r = e.selected_range();
        let result = q
            .compile()
            .and_then(|re| q.plan(&re, &e.value()[r.clone()]));
        match result {
            Ok(edits) => self.edit_text(
                edits
                    .into_iter()
                    .map(|(at, v)| (at.start + r.start..at.end + r.start, v))
                    .collect(),
                w,
                cx,
            ),
            Err(e) => self.notify(Toast::warning(e.to_string()), w, cx),
        }
    }
    fn commit_project(&mut self, undo: bool, w: &mut Window, cx: &mut Context<Self>) {
        let buffers = self.buffers(cx);
        let Some(p) = &mut self.project else { return };
        if p.token.is_some() {
            return;
        }
        if !undo {
            p.invalidate_preview(cx);
            if p.preview.is_none() || (p.batch.files.is_empty() && p.movement.is_none()) {
                cx.notify();
                return;
            }
        }
        let operation = if undo {
            &mut p.undo_move
        } else {
            &mut p.movement
        };
        if let Some((old, new, stamp)) = operation
            && (!old.is_file() || old.is_symlink() || new.exists() || stamp.is_outdated(old))
        {
            p.status = "移动前复核失败，文件已变化或目标已存在".into();
            cx.notify();
            return;
        }
        let movement = operation.take();
        let moving_notes = movement.is_some();
        if !undo {
            p.preview = None;
        }
        let mut plan = std::mem::take(if undo { &mut p.undo } else { &mut p.batch });
        let mut result = Batch::default();
        let mut disk = Vec::new();
        let mut live = Vec::new();
        for item in plan.files.drain(..).filter(|f| f.enabled) {
            match (buffers.get(&item.path), item.disk.is_some()) {
                (Some(input), false)
                    if input.read(cx).value().as_ref() == item.before
                        && !input.read(cx).is_composing() =>
                {
                    live.push((input.clone(), item))
                }
                (None, true) => disk.push(item),
                _ => result.messages.push(format!(
                    "{} 的打开状态或内容已变化，已跳过",
                    item.path.display()
                )),
            }
        }
        let token = p.token();
        let cancel = token.clone();
        p.committing = true;
        p.status = "正在逐项复核版本…".into();
        cx.notify();
        let task = cx.background_spawn(async move {
            // A note move and its references form one operation. Ordinary
            // replacements retain the per-file skip and undo behaviour.
            let moving = movement.is_some();
            if moving {
                for item in &disk {
                    let expected = &item.disk.as_ref().unwrap().0;
                    if let Err(e) = search::verify_source(&item.path, expected) {
                        result
                            .messages
                            .push(format!("{}　{e}", item.path.display()));
                    }
                }
                if !result.messages.is_empty() {
                    return (result, None);
                }
            }
            for mut item in disk {
                if cancel.load(Ordering::Relaxed) {
                    result.messages.push("已取消后续写入".into());
                    break;
                }
                match replace_file(&item) {
                    Ok(()) => {
                        let (a, b) = item.disk.as_mut().unwrap();
                        std::mem::swap(a, b);
                        std::mem::swap(&mut item.before, &mut item.after);
                        result.files.push(item)
                    }
                    Err(e) => {
                        result
                            .messages
                            .push(format!("{}　{e}", item.path.display()));
                        if moving {
                            break;
                        }
                    }
                }
            }
            let mut moved = None;
            if let Some((old, new, stamp)) = movement
                && result.messages.is_empty()
                && !cancel.load(Ordering::Relaxed)
            {
                let changed_source = result
                    .files
                    .iter()
                    .find(|item| item.path == old)
                    .and_then(|item| item.disk.as_ref());
                let safe = if let Some((expected, _)) = changed_source {
                    fs::read(&old).is_ok_and(|bytes| &bytes == expected)
                } else {
                    !stamp.is_outdated(&old)
                };
                match if safe {
                    move_file(&old, &new)
                } else {
                    Err(anyhow::anyhow!("原件发生变化，未移动"))
                } {
                    Ok(()) => {
                        for f in &mut result.files {
                            if f.path == old {
                                f.path = new.clone()
                            }
                        }
                        let stamp = FileStamp::of(&new);
                        moved = Some((old, new, stamp))
                    }
                    Err(e) => result.messages.push(e.to_string()),
                }
            }
            if moving && moved.is_none() {
                if result.messages.is_empty() {
                    result.messages.push("已取消移动".into());
                }
                rollback_files(&mut result);
            }
            (result, moved)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (mut result, mut moved) = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                let current = s.buffers(cx);
                let unchanged = |input: &Entity<EditorState>, item: &Proposal| {
                    current.get(&item.path) == Some(input)
                        && input.read(cx).value().as_ref() == item.before
                        && !input.read(cx).is_composing()
                };
                if moved.is_some() && live.iter().any(|(input, item)| !unchanged(input, item)) {
                    let (old, new, stamp) = moved.take().unwrap();
                    result.messages.push("打开的文件已变化，取消移动".into());
                    if stamp.is_some_and(|v| !v.is_outdated(&new)) && move_file(&new, &old).is_ok()
                    {
                        for item in &mut result.files {
                            if item.path == new {
                                item.path = old.clone();
                            }
                        }
                        rollback_files(&mut result);
                    } else {
                        result
                            .messages
                            .push("原路径或目标已发生变化，无法安全撤回移动，请核对文件".into());
                    }
                } else if !moving_notes || moved.is_some() {
                    for (input, mut item) in live {
                        if current.get(&item.path) != Some(&input)
                            || input.read(cx).value().as_ref() != item.before
                            || input.read(cx).is_composing()
                        {
                            result
                                .messages
                                .push(format!("{} 的内容已变化，已跳过", item.path.display()));
                            continue;
                        }
                        let edit = kernova_text::delta(&item.before, &item.after);
                        input.update(cx, |e, cx| {
                            e.begin_undo_group();
                            e.replace_ranges([edit], w, cx);
                            e.end_undo_group();
                        });
                        if let Some((old, new, _)) = &moved
                            && item.path == *old
                        {
                            item.path = new.clone();
                        }
                        std::mem::swap(&mut item.before, &mut item.after);
                        result.files.push(item);
                    }
                }
                let inverse = moved
                    .as_ref()
                    .and_then(|(old, new, stamp)| Some((new.clone(), old.clone(), stamp.clone()?)));
                if let Some((old, new, _)) = moved {
                    for other in cx
                        .global::<Open>()
                        .0
                        .clone()
                        .iter()
                        .filter_map(|e| e.upgrade())
                    {
                        let update = |o: &mut Workspace| {
                            if let Some(file) = &mut o.file
                                && (file.path == old
                                    || o.project.as_ref().is_some_and(|p| {
                                        p.absolute
                                            .borrow()
                                            .as_ref()
                                            .is_some_and(|(_, path)| path == &old)
                                    }))
                            {
                                file.path = new.clone()
                            }
                        };
                        if other == cx.entity() {
                            update(s);
                            s.update_title(w, cx)
                        } else {
                            other.update(cx, |o, cx| {
                                update(o);
                                cx.notify()
                            })
                        }
                    }
                    s.remember_recent(&new, cx);
                }
                let Some(p) = s.project.as_mut() else { return };
                if !p.accept(&token) {
                    return;
                }
                p.committing = false;
                p.status = format!(
                    "已处理 {} 个文件，{} 项提示",
                    result.files.len(),
                    result.messages.len()
                );
                p.batch.messages = std::mem::take(&mut result.messages);
                if !undo {
                    p.undo_move = inverse;
                    p.undo = result
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn project_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let paths = self.buffers(cx).keys().cloned().collect::<Vec<_>>();
        let show_history = !crate::state::current(cx).text_session.is_empty();
        button("project", "工作区").dropdown_menu(move |mut m, _, _| {
            m = m
                .item(command(
                    "打开文件夹    Ctrl+Shift+F",
                    &weak,
                    Self::choose_project,
                ))
                .item(command("多文件查找替换", &weak, |s, w, cx| {
                    if let Some(p) = &mut s.project {
                        p.page = Page::Search;
                        w.focus(&p.fields()[0].focus_handle(cx), cx);
                        cx.notify()
                    }
                }))
                .item(command("保存文本会话", &weak, |s, _, cx| {
                    let paths: Vec<_> = s
                        .buffers(cx)
                        .into_keys()
                        .filter(|p| p.is_absolute())
                        .collect();
                    let mut raw = Vec::new();
                    for e in cx.global::<Open>().0.iter().filter_map(|e| e.upgrade()) {
                        let view = if e == cx.entity() {
                            s as &Workspace
                        } else {
                            e.read(cx)
                        };
                        if view.text.is_some()
                            && let Some(f) = &view.file
                        {
                            let path = canonical(&f.path);
                            if paths.contains(&path) {
                                raw.push(path)
                            }
                        }
                    }
                    crate::state::update(cx, |state| {
                        state.text_session = paths;
                        state.raw_session = raw;
                    })
                }));
            if show_history {
                m = m.item(command("恢复文本会话", &weak, |s, _, cx| {
                    let opened = s.buffers(cx);
                    let state = crate::state::current(cx);
                    for p in state.text_session {
                        if p.is_file() && !opened.contains_key(&p) && !kernova_text::sensitive(&p) {
                            if raw_session_path(&p, &state.raw_session) {
                                super::open_raw(p, cx)
                            } else {
                                crate::workbook::open_file(p, cx)
                            }
                        }
                    }
                }))
            }
            m = m
                .item(command("同文件双视图", &weak, |s, w, cx| {
                    s.split_text(None, w, cx)
                }))
                .item(command("结束双视图", &weak, |s, _, cx| {
                    if let Some(p) = &mut s.project {
                        p.split = None;
                        cx.notify()
                    }
                }))
                .item(command("与磁盘版本对比 / 合并", &weak, Self::compare_disk))
                .item(command("跟随日志末尾 / 暂停", &weak, Self::toggle_tail));
            for path in paths.iter() {
                let path = path.clone();
                m = m.item(command(
                    format!(
                        "与 {} 并排",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    &weak,
                    move |s, w, cx| s.split_text(Some(&path), w, cx),
                ))
            }
            m
        })
    }
}
fn rollback_files(result: &mut Batch) {
    let mut pending = Vec::new();
    for item in result.files.drain(..).rev() {
        // The inverse proposal checks the bytes we just wrote. Never overwrite
        // someone else's edit, even when unwinding a failed move.
        if let Err(e) = replace_file(&item) {
            result
                .messages
                .push(format!("{} 未能回滚，{e}", item.path.display()));
            pending.push(item);
        }
    }
    result.files = pending;
}
fn replace_file(item: &Proposal) -> anyhow::Result<()> {
    let (a, b) = item.disk.as_ref().context("缺少原始字节")?;
    let stamp = FileStamp::of(&item.path).context("文件不可读")?;
    search::checked_write(&item.path, a, b, |path, bytes| {
        ensure!(
            crate::versions::save(path, Some(&stamp), || {
                kernova_format::save_source_bytes_checked(path, bytes, Some(&stamp))
            })?
            .is_some(),
            "外部修改冲突"
        );
        Ok(())
    })
}
fn move_file(old: &Path, new: &Path) -> anyhow::Result<()> {
    ensure!(!old.is_symlink() && !new.exists(), "目标已存在或原件已变化");
    // Same-volume, no-clobber move. Never replace a raced destination.
    fs::hard_link(old, new)?;
    if let Err(e) = fs::remove_file(old) {
        let _ = fs::remove_file(new);
        return Err(e.into());
    }
    Ok(())
}

impl Workspace {
    pub(in crate::workspace) fn save_focused_peer(
        &self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(split) = self.project.as_ref().and_then(|p| p.split.as_ref()) else {
            return false;
        };
        if !split.editor.focus_handle(cx).is_focused(w) {
            return false;
        }
        let Some(source) = &split.primary else {
            return true;
        };
        if self.markdown.as_ref().is_some_and(|m| m.input == *source) {
            return false;
        }
        for peer in cx.global::<Open>().0.iter().filter_map(|e| e.upgrade()) {
            if peer == cx.entity() {
                continue;
            }
            let other = peer.read(cx);
            if other.markdown.as_ref().is_some_and(|m| m.input == *source)
                && let Some(handle) = other.project.as_ref().and_then(|p| p.handle)
            {
                cx.defer(move |cx| {
                    let _ =
                        handle.update(cx, |_, w, cx| peer.update(cx, |s, cx| s.save(None, w, cx)));
                });
                break;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::config;
    use crate::workspace::ribbon::tests::settle;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::fs;

    #[gpui_kit::test]
    async fn batch_replaces_an_open_buffer_and_a_closed_file_and_rolls_back(
        cx: &mut TestAppContext,
    ) {
        let (dir, w, view) = config(cx).await;
        let file = dir.path().join("closed.yaml");
        fs::write(&file, "port: 8080\r\n").unwrap();
        let original = fs::read(dir.path().join("中文.yaml")).unwrap();
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let p = s.project.as_mut().unwrap();
                p.root = Some(dir.path().canonicalize().unwrap());
                for (field, val) in p.fields().iter().zip(["8080", "8081", "*.yaml"]) {
                    field.update(cx, |f, cx| f.set_value(val, w, cx))
                }
                s.search_project(true, false, cx)
            })
        })
        .unwrap();
        settle(w, cx);
        cx.read(|cx| {
            let p = view.read(cx).project.as_ref().unwrap();
            assert_eq!(p.batch.files.len(), 2, "{}", p.status);
            assert_eq!(p.batch.files.iter().filter(|f| f.disk.is_some()).count(), 1);
        });
        assert_eq!(fs::read(&file).unwrap(), b"port: 8080\r\n");
        for undo in [false, true] {
            cx.update_window(w, |_, w, cx| {
                view.update(cx, |s, cx| s.commit_project(undo, w, cx))
            })
            .unwrap();
            settle(w, cx);
            let port = if undo { "8080" } else { "8081" };
            cx.read(|cx| {
                let s = view.read(cx);
                assert!(
                    s.markdown
                        .as_ref()
                        .unwrap()
                        .input
                        .read(cx)
                        .value()
                        .contains(port)
                );
                assert_eq!(s.modified(cx), !undo);
            });
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                format!("port: {port}\r\n")
            );
            assert_eq!(fs::read(dir.path().join("中文.yaml")).unwrap(), original);
        }
    }
}

#[cfg(test)]
mod preview_tests {
    use super::super::tests::config;
    use crate::workspace::ribbon::tests::settle;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::fs;

    #[gpui_kit::test]
    async fn editing_a_replacement_invalidates_the_preview(cx: &mut TestAppContext) {
        let (dir, w, view) = config(cx).await;
        let file = dir.path().join("closed.yaml");
        fs::write(&file, "port: 8080\r\n").unwrap();
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let p = s.project.as_mut().unwrap();
                p.root = Some(dir.path().canonicalize().unwrap());
                for (field, val) in p.fields().iter().zip(["8080", "8081", "*.yaml"]) {
                    field.update(cx, |f, cx| f.set_value(val, w, cx))
                }
                s.search_project(true, false, cx)
            })
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let p = s.project.as_mut().unwrap();
                assert_eq!(p.batch.files.len(), 2);
                p.fields()[1].update(cx, |f, cx| f.set_value("9090", w, cx));
            })
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let p = s.project.as_mut().unwrap();
                assert!(p.batch.files.is_empty());
                s.commit_project(false, w, cx);
            })
        })
        .unwrap();
        settle(w, cx);
        let after = fs::read_to_string(&file).unwrap();
        assert_eq!(after, "port: 8080\r\n");
        assert!(!after.contains("8081"), "wrote an obsolete replacement");
    }

    #[gpui_kit::test]
    async fn move_requires_every_reference_to_match(cx: &mut TestAppContext) {
        let (dir, w, view) = config(cx).await;
        let old = dir.path().join("old.md");
        let new = dir.path().join("new.md");
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        fs::write(&old, "# source\n").unwrap();
        for path in [&a, &b] {
            fs::write(path, "[go](old.md)\n").unwrap();
        }
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let p = s.project.as_mut().unwrap();
                p.root = Some(dir.path().canonicalize().unwrap());
                for (field, val) in p.fields().iter().zip(["old.md", "new.md", ""]) {
                    field.update(cx, |f, cx| f.set_value(val, w, cx))
                }
                s.search_project(true, true, cx);
            })
        })
        .unwrap();
        settle(w, cx);
        cx.read(|cx| {
            let p = view.read(cx).project.as_ref().unwrap();
            assert_eq!(p.batch.files.len(), 2, "{}", p.status);
        });
        fs::write(&b, "outside\n[go](old.md)\n").unwrap();
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| s.commit_project(false, w, cx))
        })
        .unwrap();
        settle(w, cx);
        assert!(old.exists() && !new.exists());
        assert_eq!(fs::read_to_string(&a).unwrap(), "[go](old.md)\n");
        assert_eq!(fs::read_to_string(&b).unwrap(), "outside\n[go](old.md)\n");

        // All reference checks now pass, but the destination directory
        // disappears before the actual move. Undo even the last disk write.
        let dest = dir.path().join("archive");
        fs::create_dir(&dest).unwrap();
        fs::write(&a, "[go](old.md)\r\n").unwrap();
        let before = [fs::read(&a).unwrap(), fs::read(&b).unwrap()];
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let p = s.project.as_mut().unwrap();
                p.fields()[1].update(cx, |f, cx| f.set_value("archive/new.md", w, cx));
                s.search_project(true, true, cx);
            })
        })
        .unwrap();
        settle(w, cx);
        cx.read(|cx| {
            let p = view.read(cx).project.as_ref().unwrap();
            assert_eq!(p.batch.files.len(), 2, "{}", p.status);
            assert!(
                p.batch
                    .files
                    .iter()
                    .all(|f| f.after.contains("archive/new.md"))
            );
        });
        fs::remove_dir(&dest).unwrap();
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| s.commit_project(false, w, cx))
        })
        .unwrap();
        settle(w, cx);
        assert!(old.exists() && !dest.join("new.md").exists());
        assert_eq!([fs::read(&a).unwrap(), fs::read(&b).unwrap()], before);
        cx.read(|cx| {
            let p = view.read(cx).project.as_ref().unwrap();
            assert!(!p.batch.messages.is_empty());
            assert!(p.undo.files.is_empty());
        });
    }
}

#[cfg(test)]
mod session_tests {
    #[test]
    fn restore_legacy_csv_and_explicit_raw_markdown_as_source() {
        let dir = tempfile::tempdir().unwrap();
        let markdown = dir.path().join("source.md");
        let csv = dir.path().join("table.CSV");
        let raw = vec![markdown.clone()];
        assert!(!super::raw_session_path(&markdown, &[]));
        for (file, modes) in [(&csv, &[][..]), (&markdown, raw.as_slice())] {
            let text = "r1,\"00123\"\r\nr2,2";
            std::fs::write(file, text).unwrap();
            let force = super::raw_session_path(file, modes);
            assert!(force);
            let super::Loaded::Raw(source) = super::load(file, force, None, 0).unwrap() else {
                panic!("expected raw source")
            };
            assert_eq!(source.original.expanded(&source.original.text, None), text);
        }
    }
}
