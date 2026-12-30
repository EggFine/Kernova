use super::{
    view::{button, command},
    *,
};
use anyhow::{Context as _, bail, ensure};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
};
use kernova_text::{Edit, Index, Kind, Operation};
use neo_ui::{DropdownMenu as _, Input, SmoothUniformListExt as _};

fn show_structure_tree(w: &Window) -> bool {
    w.viewport_size().width >= px(730.)
}

#[derive(Default)]
pub(super) struct Tools {
    generation: u64,
    working: bool,
    pub(super) index: Option<Arc<Index>>,
    selected: Option<usize>,
    collapsed: std::collections::HashSet<String>,
    scroll: neo_ui::SmoothUniformScroll,
    active: std::cell::Cell<Option<usize>>,
    filtered: std::cell::RefCell<Option<FilteredRows>>,
    preview: Option<Preview>,
    strict: bool,
    pub(super) schema: Option<Arc<serde_json::Value>>,
}
struct FilteredRows {
    query: String,
    ids: Arc<Vec<usize>>,
}
struct Preview {
    edits: Vec<Edit>,
    copy: Option<(String, Language)>,
    diff: String,
}

impl Session {
    pub(in crate::workspace) fn source_selection(&mut self, range: &Range<usize>) {
        if let Some(entry) = self
            .tools
            .selected
            .and_then(|id| self.tools.index.as_ref()?.entries.get(id))
            && entry.target.as_ref().unwrap_or(&entry.value) != range
        {
            self.tools.selected = None;
        }
    }
}
impl Workspace {
    /// One in flight. Further edits update the generation only, and completion
    /// schedules the newest version, never a queue of stale parses.
    pub(super) fn index_text(&mut self, cx: &mut Context<Self>) {
        let Some(t) = &mut self.text else { return };
        static NEXT_INDEX: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        t.tools.generation = NEXT_INDEX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        t.tools.index = None;
        t.tools.filtered.get_mut().take();
        t.tools.selected = None;
        t.tools.preview = None;
        if t.panel == Some(Panel::Preview) {
            t.panel = None
        }
        self.run_index(cx)
    }
    fn run_index(&mut self, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &self.markdown) else {
            return;
        };
        if t.tools.working || t.readonly() {
            return;
        }
        if matches!(
            t.language,
            Language::Text | Language::Log | Language::Csv | Language::Tsv
        ) {
            t.tools.index = Some(Arc::default());
            md.colors.set(Vec::new(), cx);
            return;
        }
        t.tools.working = true;
        let epoch = t.tools.generation;
        let input = md.input.clone();
        let rope = input.read(cx).text().clone();
        let lang = t.language;
        let trailing = !t.tools.strict;
        let schema = t.tools.schema.clone();
        let task = cx.background_spawn(async move {
            let source = rope.to_string();
            let mut idx = kernova_text::analyze(lang, &source, trailing);
            if let Some(schema) = schema
                && let Err(e) = idx.validate(&source, &schema)
            {
                idx.issue(0, format!("已跳过校验（{e}）"), false)
            }
            Arc::new(idx)
        });
        cx.spawn(async move |this, cx| {
            let idx = task.await;
            let _ = this.update(cx, |s, cx| {
                let (Some(t), Some(md)) = (&mut s.text, &s.markdown) else {
                    return;
                };
                if md.input != input {
                    return;
                }
                t.tools.working = false;
                if t.tools.generation != epoch {
                    return s.run_index(cx);
                }
                t.tools.index = Some(idx);
                s.text_highlights(cx);
                cx.notify()
            });
        })
        .detach()
    }
    fn pick_entry(&mut self, id: usize, generation: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self
            .text
            .as_mut()
            .filter(|t| t.tools.generation == generation)
        else {
            return;
        };
        let Some(idx) = t.tools.index.as_ref() else {
            return;
        };
        let Some(e) = idx.entries.get(id) else { return };
        let md = self.markdown.as_ref().unwrap();
        let source = md.input.read(cx).value();
        let Some(raw) = source.get(e.value.clone()) else {
            return;
        };
        let val = if e.inline {
            kernova_text::unquote(raw).unwrap_or_else(|_| raw.into())
        } else {
            String::new()
        };
        t.value.update(cx, |field, cx| field.set_value(val, w, cx));
        t.tools.selected = Some(id);
        let range = e.target.clone().unwrap_or_else(|| e.value.clone());
        self.select_text(range, w, cx);
        cx.notify()
    }
    pub(super) fn locate_pointer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &self.text else { return };
        let Some(idx) = t.tools.index.as_ref() else {
            return;
        };
        let query = t.query.read(cx).value();
        let matched = t
            .tools
            .filtered
            .borrow()
            .as_ref()
            .filter(|c| {
                !query.is_empty() && !query.starts_with('/') && c.query == query.to_lowercase()
            })
            .and_then(|c| c.ids.first().copied());
        match idx.find(&query) {
            Ok(id) => self.pick_entry(id, t.tools.generation, w, cx),
            Err(_) if let Some(id) = matched => self.pick_entry(id, t.tools.generation, w, cx),
            Err(e) => self.notify(Toast::warning(e.to_string()), w, cx),
        }
    }
    pub(super) fn next_issue(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&self.text, &self.markdown) else {
            return;
        };
        let Some(idx) = &t.tools.index else { return };
        let here = md.input.read(cx).cursor();
        if let Some(p) = idx
            .issues
            .iter()
            .find(|p| p.at > here)
            .or_else(|| idx.issues.first())
        {
            let message = p.message.clone();
            self.select_text(p.at..p.at, w, cx);
            self.notify(Toast::warning(message), w, cx)
        }
    }
    fn apply_field(
        &mut self,
        op: Option<Operation>,
        generation: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(t), Some(md)) = (&self.text, &self.markdown) else {
            return;
        };
        let (Some(idx), Some(id)) = (&t.tools.index, t.tools.selected) else {
            return;
        };
        if generation != t.tools.generation {
            return;
        }
        let source = md.input.read(cx).text().clone();
        let value = t.value.read(cx).value().to_string();
        let field = t.query.read(cx).value().to_string();
        let lang = t.language;
        let idx = idx.clone();
        if op.is_some() && lang != Language::Json {
            return;
        }
        let task = cx.background_spawn(async move {
            let source = source.to_string();
            let edits = if let Some(op) = op {
                idx.change(&source, id, op, &field, &value)
            } else {
                idx.edit(&source, lang, id, &value).map(|e| vec![e])
            };
            (edits, field, value)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (result, field, value) = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                if s.text.as_ref().is_none_or(|t| {
                    t.tools.generation != generation
                        || t.tools.selected != Some(id)
                        || t.query.read(cx).value().as_ref() != field.as_str()
                        || t.value.read(cx).value().as_ref() != value.as_str()
                }) {
                    return;
                }
                match result {
                    Ok(edits) => s.edit_text(edits, w, cx),
                    Err(e) => s.notify(Toast::warning(e.to_string()), w, cx),
                }
            });
        })
        .detach()
    }
    fn plan_format(&mut self, compact: Option<bool>, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &self.markdown) else {
            return;
        };
        let e = md.input.read(cx);
        let src = e.text().clone();
        let sel = e.selected_range();
        let range = if sel.is_empty() { 0..src.len() } else { sel };
        let lang = t.language;
        let trailing = !t.tools.strict;
        let epoch = t.tools.generation;
        let input = md.input.clone();
        let task = cx.background_spawn(async move {
            let s = src.slice(range.clone()).to_string();
            let (after, copy) = if let Some(compact) = compact {
                (
                    kernova_text::format_json(&s, lang, compact, trailing)?,
                    None,
                )
            } else {
                ensure!(
                    matches!(lang, Language::Yaml | Language::Json | Language::Jsonc),
                    "请选择 YAML 或 JSON"
                );
                let yaml = lang != Language::Yaml;
                let data = kernova_text::analyze(lang, &s, trailing).convert(&s, yaml)?;
                (
                    data.clone(),
                    Some((data, if yaml { Language::Yaml } else { Language::Json })),
                )
            };
            let diff = kernova_text::preview(&s, &after);
            if diff.is_empty() {
                bail!("已经符合所选格式")
            }
            Ok::<_, anyhow::Error>(Preview {
                edits: vec![(range, after)],
                copy,
                diff,
            })
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                let Some(t) = s.text.as_mut() else { return };
                if epoch != t.tools.generation
                    || s.markdown.as_ref().is_none_or(|m| m.input != input)
                {
                    return;
                }
                match result {
                    Ok(p) => {
                        t.tools.preview = Some(p);
                        t.panel = Some(Panel::Preview);
                        cx.notify()
                    }
                    Err(e) => s.notify(Toast::warning(e.to_string()), w, cx),
                }
            });
        })
        .detach()
    }
    fn accept_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &mut self.text else { return };
        let Some(p) = t.tools.preview.take() else {
            return;
        };
        t.panel = None;
        if let Some((s, lang)) = p.copy {
            open_copy(s, lang, cx)
        } else {
            self.edit_text(p.edits, w, cx)
        }
        cx.notify()
    }
    fn choose_schema(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &self.markdown else { return };
        let input = md.input.clone();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("绑定本地 JSON Schema".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = cx.background_spawn(async move { read_schema(&path) }).await;
            let _ = this.update_in(cx, |s, w, cx| {
                if s.markdown.as_ref().is_none_or(|m| m.input != input) {
                    return;
                }
                match result {
                    Ok(value) => {
                        if let Some(t) = &mut s.text {
                            t.tools.schema = Some(Arc::new(value));
                            t.set_panel(Some(Panel::Outline), w, cx);
                            s.index_text(cx)
                        }
                    }
                    Err(e) => s.notify(Toast::error(e.to_string()), w, cx),
                }
            });
        })
        .detach()
    }
    pub(super) fn structure_menu(&self, t: &Session, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let epoch = t.tools.generation;
        let lang = t.language;
        let strict = t.tools.strict;
        button("structure-menu", "工具").dropdown_menu(move |mut m, w, _| {
            m = m.max_h(w.viewport_size().height - px(120.));
            if matches!(lang, Language::Json | Language::Jsonc) {
                m = m
                    .item(command("格式化选区或全文…", &weak, |s, w, cx| {
                        s.plan_format(Some(false), w, cx)
                    }))
                    .item(command("压缩选区或全文…", &weak, |s, w, cx| {
                        s.plan_format(Some(true), w, cx)
                    }));
                if lang == Language::Jsonc {
                    m = m.item(command(
                        if strict {
                            "允许尾逗号"
                        } else {
                            "禁止尾逗号"
                        },
                        &weak,
                        |s, _, cx| {
                            if let Some(t) = &mut s.text {
                                t.tools.strict = !t.tools.strict;
                                s.index_text(cx)
                            }
                        },
                    ));
                } else {
                    for (label, op) in [
                        ("新增（查找栏填键名，属性栏填 JSON 值）", Operation::Add),
                        ("删除所选字段或数组项", Operation::Delete),
                        ("数组项上移", Operation::Up),
                        ("数组项下移", Operation::Down),
                    ] {
                        m = m.item(command(label, &weak, move |s, w, cx| {
                            s.apply_field(Some(op), epoch, w, cx)
                        }))
                    }
                }
            }
            if matches!(lang, Language::Json | Language::Jsonc | Language::Yaml) {
                m = m
                    .item(command("JSON ↔ YAML 副本…", &weak, |s, w, cx| {
                        s.plan_format(None, w, cx)
                    }))
                    .item(command("绑定本地 Schema…", &weak, Self::choose_schema))
                    .item(command("解除 Schema", &weak, |s, _, cx| {
                        if let Some(t) = &mut s.text {
                            t.tools.schema = None;
                            s.index_text(cx)
                        }
                    }));
            }
            m.item(command("下一处问题    F8", &weak, Self::next_issue))
                .item(command("全部折叠", &weak, |s, _, cx| {
                    if let Some(md) = &s.markdown {
                        md.input.update(cx, |e, cx| e.fold_all(cx))
                    }
                }))
                .item(command("全部展开", &weak, |s, _, cx| {
                    if let Some(md) = &s.markdown {
                        md.input.update(cx, |e, cx| e.unfold_all(cx))
                    }
                }))
        })
    }
    pub(super) fn inspector(&self, t: &Session, w: &Window, cx: &Context<Self>) -> Option<Div> {
        if let (Some(Panel::Preview), Some(p)) = (t.panel, &t.tools.preview) {
            return Some(
                v_flex()
                    .p_2()
                    .bg(cx.theme().muted)
                    .child(
                        h_flex()
                            .child(if p.copy.is_some() {
                                "新建副本时可能丢失注释、排版和类型写法，请检查精度与日期"
                            } else {
                                "检查变更（可一次撤销）"
                            })
                            .child(
                                button("confirm-preview", "确认")
                                    .on_click(cx.listener(|s, _, w, cx| s.accept_preview(w, cx))),
                            )
                            .child(button("cancel-preview", "取消").on_click(cx.listener(
                                |s, _, _, cx| {
                                    if let Some(t) = &mut s.text {
                                        t.panel = None;
                                        t.tools.preview = None
                                    }
                                    cx.notify()
                                },
                            ))),
                    )
                    .child(
                        div()
                            .id("text-diff")
                            .h(px(155.))
                            .overflow_y_scroll()
                            .child(p.diff.clone()),
                    ),
            );
        }
        if t.panel != Some(Panel::Outline) {
            return None;
        }
        let status = |label: String| {
            h_flex()
                .h(px(46.))
                .flex_none()
                .px_2()
                .bg(cx.theme().muted)
                .text_sm()
                .child(label)
        };
        let Some(idx) = t.tools.index.as_ref() else {
            return Some(status(
                if t.readonly() {
                    "只读预览"
                } else {
                    "正在更新结构…"
                }
                .into(),
            ));
        };
        let cursor = self.markdown.as_ref()?.input.read(cx).cursor();
        let Some(id) = t.tools.selected.or_else(|| idx.current(cursor)) else {
            return Some(status(if let Some(p) = idx.issues.first() {
                format!("{}（按 F8 定位）", p.message)
            } else {
                format!(
                    "{}（{} 项）　{}",
                    t.language.label(),
                    idx.entries.len(),
                    if show_structure_tree(w) {
                        "输入关键词筛选结构，点击字段查看属性"
                    } else {
                        "输入关键词，从候选路径中选择字段"
                    }
                )
            }));
        };
        let e = idx.entries.get(id)?;
        let ptr = e.path.clone();
        let epoch = t.tools.generation;
        let label = if !show_structure_tree(w) && !e.key.is_empty() {
            &e.key
        } else if e.path.is_empty() {
            "根节点"
        } else {
            &e.path
        };
        Some(
            h_flex()
                .h(px(46.))
                .flex_none()
                .px_2()
                .py_1()
                .gap_1()
                .bg(cx.theme().muted)
                .child(div().flex_1().min_w_0().truncate().child(format!(
                    "{}（{}，第 {} 行）",
                    label,
                    e.kind.name(),
                    e.line
                )))
                .child(
                    button("copy-pointer", "复制路径").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(ptr.clone()))
                    }),
                )
                .when(t.tools.selected.is_none(), |bar| {
                    bar.child(
                        button("show-value", "查看").on_click(
                            cx.listener(move |s, _, w, cx| s.pick_entry(id, epoch, w, cx)),
                        ),
                    )
                })
                .when(
                    t.tools.selected.is_some() && e.kind.scalar() && !e.inline,
                    |bar| bar.child("请在源码编辑"),
                )
                .when(
                    t.tools.selected.is_some()
                        && !idx.blocked
                        && !e.protected
                        && (e.inline
                            || (matches!(e.kind, Kind::Map | Kind::List)
                                && t.language == Language::Json)),
                    |bar| {
                        bar.child(
                            div()
                                .w(px(if w.viewport_size().width > px(850.) {
                                    255.
                                } else {
                                    130.
                                }))
                                .child(Input::new(&t.value)),
                        )
                        .when(e.inline, |bar| {
                            bar.child(button("apply-value", "应用").on_click(
                                cx.listener(move |s, _, w, cx| s.apply_field(None, epoch, w, cx)),
                            ))
                        })
                    },
                ),
        )
    }
    pub(super) fn structure_side(
        &self,
        t: &Session,
        w: &Window,
        cx: &Context<Self>,
        compact: bool,
    ) -> Option<AnyElement> {
        if compact == show_structure_tree(w)
            || !(t.panel == Some(Panel::Outline) || (compact && t.panel == Some(Panel::Jump)))
        {
            return None;
        }
        let epoch = t.tools.generation;
        let q = t.query.read(cx).value().to_lowercase();
        if compact
            && (q.trim().is_empty() || q.split(':').all(|part| part.parse::<usize>().is_ok()))
        {
            return None;
        }
        let source = self.markdown.as_ref()?.input.read(cx).text();
        let mut side = v_flex()
            .id("text-index")
            .when(compact, |s| s.w_full().h(px(138.)))
            .when(!compact, |s| s.h_full().w(px(235.)))
            .flex_none()
            .p_2()
            .text_sm()
            .border_r_1()
            .border_color(cx.theme().border);
        let Some(index) = t.tools.index.as_ref() else {
            return Some(side.into_any_element());
        };
        if !compact {
            let mut notices = v_flex()
                .id("structure-notices")
                .overflow_y_scroll()
                .max_h(relative(0.35))
                .flex_none();
            if !index.issues.is_empty() {
                notices = notices.child(format!("问题（{}）", index.issues.len()));
                for (i, p) in index.issues.iter().take(40).enumerate() {
                    let pos = p.at;
                    notices = notices.child(
                        div()
                            .id(("problem", i))
                            .py_1()
                            .cursor_pointer()
                            .text_color(if p.error {
                                cx.theme().danger
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(p.message.clone())
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.select_text(pos..pos, w, cx)),
                            ),
                    )
                }
            }
            for (i, (path, ty)) in index.hints.iter().take(32).enumerate() {
                let (parent, key) = path.rsplit_once('/')?;
                let field = key.replace("~1", "/").replace("~0", "~");
                let object = index.find(parent).ok();
                let raw = match ty.as_str() {
                    "number" | "integer" => "0",
                    "boolean" => "false",
                    "array" => "[]",
                    "object" => "{}",
                    "null" => "null",
                    _ => "\"\"",
                };
                notices = notices.child(
                    div()
                        .id(("complete", i))
                        .py_1()
                        .cursor_pointer()
                        .text_color(cx.theme().primary)
                        .child(format!("＋ {path}（{ty}）"))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            let (Some(id), Some(t), Some(md)) = (object, &mut s.text, &s.markdown)
                            else {
                                return;
                            };
                            if t.tools.generation != epoch {
                                return;
                            }
                            let Some(index) = t.tools.index.as_ref() else {
                                return;
                            };
                            let src = md.input.read(cx).value();
                            match index.complete_key(&src, t.language, id, &field, raw) {
                                Ok(edit) => {
                                    let edits = vec![edit];
                                    if let Ok(after) = kernova_text::apply(&src, edits.clone()) {
                                        t.tools.preview = Some(Preview {
                                            diff: kernova_text::preview(&src, &after),
                                            edits,
                                            copy: None,
                                        });
                                        t.panel = Some(Panel::Preview);
                                        cx.notify()
                                    }
                                }
                                Err(error) => s.notify(Toast::warning(error.to_string()), w, cx),
                            }
                        })),
                )
            }
            if !index.issues.is_empty() || !index.hints.is_empty() {
                side = side.child(notices)
            }
            side = side.child(
                div()
                    .py_2()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("结构（{}）", index.entries.len())),
            );
        }
        // The common, fully expanded tree needs neither an ID vector nor
        // any row widgets outside the viewport. Only rebuild a filtered
        // index when the query, source revision or collapsed paths change.
        let ids = if q.is_empty() && t.tools.collapsed.is_empty() {
            None
        } else {
            let mut cache = t.tools.filtered.borrow_mut();
            if cache.as_ref().is_none_or(|c| c.query != q) {
                let mut hidden_until = 0;
                let ids = index
                    .entries
                    .iter()
                    .enumerate()
                    .filter_map(|(id, e)| {
                        if q.is_empty() {
                            if e.span.start < hidden_until {
                                return None;
                            }
                            if t.tools.collapsed.contains(&e.path) {
                                hidden_until = e.value.end;
                            }
                            Some(id)
                        } else {
                            (e.path.to_lowercase().contains(&q)
                                || (e.kind.scalar()
                                    && e.value.len() < 4096
                                    && source
                                        .slice(e.value.clone())
                                        .to_string()
                                        .to_lowercase()
                                        .contains(&q)))
                            .then_some(id)
                        }
                    })
                    .collect();
                *cache = Some(FilteredRows {
                    query: q.clone(),
                    ids: Arc::new(ids),
                });
                t.tools.scroll.scroll_to_top();
            }
            cache.as_ref().map(|c| c.ids.clone())
        };
        let count = ids.as_ref().map_or(index.entries.len(), |v| v.len());
        if compact && count == 0 {
            return Some(
                div()
                    .px_2()
                    .text_sm()
                    .child("没有匹配的字段")
                    .into_any_element(),
            );
        }
        let current = t
            .tools
            .selected
            .or_else(|| index.current(self.markdown.as_ref()?.input.read(cx).cursor()));
        if t.tools.active.replace(current) != current
            && q.is_empty()
            && let Some(id) = current
        {
            let visible = ids.as_ref().map_or(Some(id), |v| v.binary_search(&id).ok());
            if let Some(i) = visible {
                t.tools.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            }
        }
        let workspace = cx.weak_entity();
        let index = index.clone();
        let collapsed = t.tools.collapsed.clone();
        let subtle = cx.theme().muted_foreground;
        let muted = cx.theme().muted;
        let rows = uniform_list("structure-rows", count, move |range, _, _| {
            range
                .map(|i| {
                    let id = ids.as_ref().map_or(i, |v| v[i]);
                    let e = &index.entries[id];
                    let indent = if q.is_empty() {
                        e.path.matches('/').count().min(9)
                    } else {
                        0
                    };
                    let folded = collapsed.contains(&e.path);
                    let branch = matches!(e.kind, Kind::Map | Kind::List)
                        && q.is_empty()
                        && index.children(id).next().is_some();
                    // Keep sibling keys aligned even when a row has no disclosure arrow or type.
                    let arrow = px(18.);
                    let toggle = workspace.clone();
                    let pick = workspace.clone();
                    h_flex()
                        .id(("entry", id))
                        .test_support()
                        .h(px(32.))
                        .w_full()
                        .pl(px(indent as f32 * 12.) + if branch { px(0.) } else { arrow })
                        .cursor_pointer()
                        .rounded_sm()
                        .when(current == Some(id), |d| d.bg(muted))
                        .hover(move |d| d.bg(muted))
                        .when(branch, |row| {
                            row.child(
                                div()
                                    .id(("branch", id))
                                    .w(arrow)
                                    .flex_none()
                                    .text_color(subtle)
                                    .child(if folded { "▸" } else { "▾" })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let _ = toggle.update(cx, |s, cx| {
                                            if let Some(t) = &mut s.text
                                                && t.tools.generation == epoch
                                                && let Some(entry) = t
                                                    .tools
                                                    .index
                                                    .as_ref()
                                                    .and_then(|i| i.entries.get(id))
                                            {
                                                if !t.tools.collapsed.remove(&entry.path) {
                                                    t.tools.collapsed.insert(entry.path.clone());
                                                }
                                                t.tools.filtered.get_mut().take();
                                                cx.notify();
                                            }
                                        });
                                    }),
                            )
                        })
                        .child(div().w(px(22.)).flex_none().text_color(subtle).child(
                            match e.kind {
                                Kind::Map => "{}",
                                Kind::List => "[]",
                                Kind::Alias => "↗",
                                _ => "",
                            },
                        ))
                        .child(div().min_w_0().truncate().child(if q.is_empty() {
                            e.key.clone()
                        } else {
                            e.path.clone()
                        }))
                        .on_click(move |_, w, cx| {
                            let _ = pick.update(cx, |s, cx| s.pick_entry(id, epoch, w, cx));
                        })
                })
                .collect::<Vec<_>>()
        })
        .size_full()
        .smooth_scrollbar("text-tree-scroll", &t.tools.scroll);
        side = side.child(div().flex_1().min_h_0().child(rows));
        Some(side.into_any_element())
    }
}
pub(super) fn read_schema(path: &Path) -> anyhow::Result<serde_json::Value> {
    ensure!(path.metadata()?.len() < 1024 * 1024, "Schema 超过 1 MiB");
    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path)?).context("Schema 不是有效的 JSON")?;
    Ok(value)
}
pub(super) fn open_copy(s: String, language: Language, cx: &mut App) {
    let task = super::super::open_window(cx);
    cx.spawn(async move |cx| {
        let (handle, view) = task.await?;
        handle.update(cx, |_, w, cx| {
            view.update(cx, |this, cx| {
                let session = Session::new(Original::read(&[], None), language, None, w, cx);
                this.begin_text(session, Some(s), w, cx)
            })
        })
    })
    .detach_and_log_err(cx)
}

impl Workspace {
    pub(in crate::workspace) fn text_highlights(&self, cx: &mut App) {
        use gpui_kit::component::input::{FoldRange, TextDecoration};
        let (Some(t), Some(md)) = (&self.text, &self.markdown) else {
            return;
        };
        let Some(idx) = &t.tools.index else { return };
        let mut colors = vec![];
        let mut folds = vec![];
        let input = md.input.read(cx);
        let text = input.text();
        for problem in idx.issues.iter().take(150) {
            if problem.at >= text.len() {
                continue;
            }
            let start = problem.at;
            let end = text
                .slice(start..)
                .chars()
                .next()
                .map_or(start, |c| start + c.len_utf8());
            colors.push(TextDecoration {
                range: start..end,
                style: HighlightStyle {
                    background_color: Some(if problem.error {
                        cx.theme().danger.opacity(0.23)
                    } else {
                        cx.theme().primary.opacity(0.12)
                    }),
                    ..Default::default()
                },
            })
        }
        let local = matches!(
            t.language,
            Language::Ini | Language::Powershell | Language::Properties
        );
        if local {
            let rows = text.to_string().lines().count();
            for (i, e) in idx.entries.iter().enumerate().take(5000) {
                colors.push(TextDecoration {
                    range: e.value.clone(),
                    style: HighlightStyle {
                        color: Some(cx.theme().primary),
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                });
                if e.key.starts_with('[') || t.language == Language::Powershell {
                    let end = idx.entries[i + 1..]
                        .iter()
                        .find(|e| e.key.starts_with('[') || t.language == Language::Powershell)
                        .map_or(rows, |e| e.line - 1);
                    if end > e.line {
                        folds.push(FoldRange::new(e.line - 1, end - 1))
                    }
                }
            }
        }
        if local {
            md.input
                .update(cx, |e, cx| e.apply_highlighter_fold_candidates(folds, cx))
        }
        md.colors.set(colors, cx)
    }
}
