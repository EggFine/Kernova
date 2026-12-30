use super::{view::button, *};
use gpui_kit::{
    component::{
        ActiveTheme as _, h_flex,
        input::{Editor, InputEvent},
        v_flex,
    },
    prelude::FluentBuilder as _,
};
use std::time::Duration;
pub(super) struct Split {
    pub(super) editor: Entity<EditorState>,
    pub(super) primary: Option<Entity<EditorState>>,
    _events: Vec<Subscription>,
    pub(super) disk: Option<(Original, FileStamp)>,
    diff: Option<String>,
}
fn sync(target: &Entity<EditorState>, other: &Entity<EditorState>, w: &mut Window, cx: &mut App) {
    let new = other.read(cx).text();
    let old = target.read(cx);
    if old.is_composing() || old.text() == new {
        return;
    }
    let edit = kernova_text::delta(&old.value(), &other.read(cx).value());
    let scroll = old.scroll_offset();
    let selections = old
        .selections()
        .into_iter()
        .map(|(r, back)| {
            let map = |i: usize| {
                if i <= edit.0.start {
                    i
                } else if i < edit.0.end {
                    edit.0.start + edit.1.len()
                } else {
                    i - edit.0.len() + edit.1.len()
                }
            };
            (map(r.start)..map(r.end), back)
        })
        .collect();
    target.update(cx, |e, cx| {
        e.begin_undo_group();
        e.replace_ranges([edit], w, cx);
        e.end_undo_group();
        e.set_selections(selections, cx);
        e.set_scroll_offset(scroll, cx)
    })
}
impl Workspace {
    pub(super) fn split_text(
        &mut self,
        path: Option<&Path>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let primary = if let Some(path) = path {
            self.buffers(cx).get(path).cloned()
        } else {
            self.markdown.as_ref().map(|m| m.input.clone())
        };
        let Some(primary) = primary else { return };
        if self.text.as_ref().is_none_or(Session::readonly) {
            return;
        }
        let lang = primary.read(cx).language_name();
        let text = primary.read(cx).value();
        let mirror = cx.new(|cx| {
            EditorState::new(w, cx)
                .language(lang)
                .line_number(true)
                .searchable(true)
                .default_value(text)
        });
        let a = primary.clone();
        let b = mirror.clone();
        let events = vec![
            cx.subscribe_in(&mirror, w, move |_, source, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    sync(&a, source, w, cx)
                }
            }),
            cx.subscribe_in(&primary, w, move |_, source, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    sync(&b, source, w, cx)
                }
            }),
        ];
        self.project.as_mut().unwrap().split = Some(Split {
            editor: mirror,
            primary: Some(primary),
            _events: events,
            disk: None,
            diff: None,
        });
        cx.notify()
    }
    pub(super) fn split_editor(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let split = self.project.as_ref()?.split.as_ref()?;
        if w.viewport_size().width < px(740.) {
            return None;
        }
        let disk = split.disk.is_some();
        let same = split.primary.as_ref() == Some(&self.markdown.as_ref()?.input);
        let detached = !disk
            && !same
            && !self
                .buffers(cx)
                .values()
                .any(|input| Some(input) == split.primary.as_ref());
        let mut body = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .capture_action(
                cx.listener(move |s, _: &gpui_kit::component::input::Undo, w, cx| {
                    if same {
                        cx.stop_propagation();
                        s.markdown_history(true, w, cx)
                    }
                }),
            )
            .capture_action(
                cx.listener(move |s, _: &gpui_kit::component::input::Redo, w, cx| {
                    if same {
                        cx.stop_propagation();
                        s.markdown_history(false, w, cx)
                    }
                }),
            )
            .border_l_1()
            .border_color(cx.theme().border);
        body = body.child(
            h_flex()
                .gap_1()
                .child(if disk {
                    "磁盘版本"
                } else if detached {
                    "对照文件已关闭（只读）"
                } else if same {
                    "同文件"
                } else {
                    "对照文件"
                })
                .child(
                    button("splitdiff", "行差异").on_click(cx.listener(|s, _, _, cx| {
                        if let (Some(p), Some(md)) = (&mut s.project, &s.markdown)
                            && let Some(split) = &mut p.split
                        {
                            split.diff = if split.diff.is_some() {
                                None
                            } else {
                                Some(kernova_text::preview(
                                    &md.input.read(cx).value(),
                                    &split.editor.read(cx).value(),
                                ))
                            };
                            cx.notify()
                        }
                    })),
                )
                .when(disk, |bar| {
                    bar.child(
                        button("merge", "合并")
                            .on_click(cx.listener(|s, _, w, cx| s.merge_disk(w, cx))),
                    )
                })
                .child(
                    button("splitclose", "关闭").on_click(cx.listener(|s, _, _, cx| {
                        if let Some(p) = &mut s.project {
                            p.split = None;
                            cx.notify()
                        }
                    })),
                ),
        );
        if let Some(diff) = &split.diff {
            body = body.child(
                div()
                    .id("line-diff")
                    .max_h(px(195.))
                    .overflow_y_scroll()
                    .text_sm()
                    .child(if diff.is_empty() {
                        "内容一致".into()
                    } else {
                        diff.clone()
                    }),
            )
        }
        Some(
            body.child(
                div().flex_1().min_h_0().child(
                    Editor::new(&split.editor)
                        .readonly(disk || detached)
                        .size_full(),
                ),
            )
            .into_any_element(),
        )
    }
    pub(super) fn compare_disk(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(file), Some(t), Some(md)) = (&self.file, &self.text, &self.markdown) else {
            return;
        };
        if t.readonly() {
            return;
        }
        let path = file.path.clone();
        let enc = t.original.encoding;
        let id = md.input.clone();
        let task = cx.background_spawn(async move { load(&path, true, Some(enc), 0) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                if s.markdown.as_ref().is_none_or(|m| m.input != id) {
                    return;
                }
                if let Ok(Loaded::Raw(raw)) = result
                    && let Some(stamp) = raw.stamp
                    && raw.original.warning.is_none()
                {
                    let editor = cx.new(|cx| {
                        EditorState::new(w, cx)
                            .line_number(true)
                            .default_value(raw.original.text.clone())
                    });
                    let diff = kernova_text::preview(&id.read(cx).value(), &raw.original.text);
                    s.project.as_mut().unwrap().split = Some(Split {
                        editor,
                        primary: None,
                        _events: vec![],
                        disk: Some((raw.original, stamp)),
                        diff: Some(diff),
                    });
                    cx.notify()
                } else {
                    s.notify(Toast::warning("无法读取可合并的磁盘版本"), w, cx)
                }
            });
        })
        .detach()
    }
    fn merge_disk(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md), Some(split)) = (
            &self.text,
            &self.markdown,
            self.project.as_mut().and_then(|p| p.split.as_mut()),
        ) else {
            return;
        };
        let Some((disk, stamp)) = &split.disk else {
            return;
        };
        if self.busy
            || self
                .file
                .as_ref()
                .is_none_or(|f| !f.path.is_file() || stamp.is_outdated(&f.path))
        {
            self.project.as_mut().unwrap().split = None;
            self.notify(Toast::warning("文件已变化或正在保存，请重新比较"), w, cx);
            cx.notify();
            return;
        }
        let ours = md.input.read(cx).value();
        let Ok(merged) = kernova_text::merge(&t.original.text, &ours, &disk.text) else {
            self.notify(
                Toast::warning("同一区间都有修改，请对照编辑并另存副本"),
                w,
                cx,
            );
            return;
        };
        let edit = kernova_text::delta(&ours, &merged);
        let baseline = Baseline {
            original: disk.clone(),
            ending: None,
        };
        if let Some(file) = &mut self.file {
            file.stamp = Some(stamp.clone())
        }
        self.edit_text(vec![edit], w, cx);
        self.text_saved(baseline, cx);
        self.project.as_mut().unwrap().split = None;
        self.update_title(w, cx);
        cx.notify()
    }
    pub(super) fn toggle_tail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.modified(cx) || self.file.is_none() {
            self.notify(Toast::warning("跟随前请先保存"), w, cx);
            return;
        }
        let Some(t) = &mut self.text else { return };
        if t.follow.take().is_some() {
            cx.notify();
            return;
        }
        let path = self.file.as_ref().unwrap().path.clone();
        let initial = t
            .page
            .map(|p| p.total)
            .or_else(|| path.metadata().ok().map(|m| m.len()))
            .unwrap_or(0);
        let enc = t.original.encoding;
        t.follow = Some(cx.spawn_in(w, async move |this, cx| {
            let mut last = (initial, None);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(850))
                    .await;
                let file = path.clone();
                let Some((new, at, read)) = cx
                    .background_spawn(async move {
                        let meta = file.metadata().ok()?;
                        let new = (meta.len(), meta.modified().ok());
                        if new == last {
                            return None;
                        }
                        let offset = if kernova_text::needs_pages(&file).ok()? {
                            new.0.saturating_sub(kernova_text::PAGE)
                        } else {
                            0
                        };
                        Some((new, offset, load(&file, true, Some(enc), offset)))
                    })
                    .await
                else {
                    continue;
                };
                last = new;
                let Ok(Loaded::Raw(raw)) = read else { continue };
                if this
                    .update_in(cx, |s, w, cx| {
                        if s.modified(cx)
                            || s.busy
                            || s.file.as_ref().is_none_or(|f| f.path != path)
                        {
                            return false;
                        }
                        let Some(t) = &mut s.text else { return false };
                        if raw.original.warning.is_some() && at == 0 {
                            return false;
                        }
                        let task = t.follow.take();
                        let lang = t.language;
                        s.accept_text(path.clone(), *raw, w, cx);
                        if let Some(t) = &mut s.text {
                            t.follow = task;
                            t.language = lang
                        }
                        let end = s.markdown.as_ref().unwrap().input.read(cx).text().len();
                        s.select_text(end..end, w, cx);
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    break;
                }
            }
        }));
        cx.notify()
    }
}

#[cfg(test)]
mod disk_tests {
    #[gpui_kit::test]
    async fn saving_invalidates_an_older_disk_comparison(cx: &mut gpui_kit::TestAppContext) {
        use crate::workspace::ribbon::tests::{press, settle};
        use gpui_kit::AppContext as _;
        let (dir, w, view) = super::super::tests::config(cx).await;
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                s.edit_text(vec![(0..0, "# saved\n".into())], w, cx);
            })
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| view.update(cx, |s, cx| s.compare_disk(w, cx)))
            .unwrap();
        settle(w, cx);
        press(w, "ctrl-s", cx);
        assert!(
            std::fs::read_to_string(dir.path().join("中文.yaml"))
                .unwrap()
                .contains("# saved")
        );
        cx.update_window(w, |_, w, cx| view.update(cx, |s, cx| s.merge_disk(w, cx)))
            .unwrap();
        settle(w, cx);
        cx.read(|cx| {
            let s = view.read(cx);
            let buf = s.markdown.as_ref().unwrap().input.read(cx).value();
            assert!(!s.modified(cx));
            assert!(
                buf.contains("# saved"),
                "stale disk snapshot removed a saved edit"
            );
        });
    }
}
