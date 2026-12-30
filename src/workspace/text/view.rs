use super::*;
use gpui_kit::{
    component::{
        ActiveTheme as _, h_flex,
        input::{Editor, TabSize},
        v_flex,
    },
    prelude::FluentBuilder as _,
};
use neo_ui::{Button, DropdownMenu as _, Input, MenuItem};

actions!(
    text_view,
    [
        Jump,
        Problems,
        FindHere,
        ReplaceHere,
        FolderSearch,
        Replay,
        NextSelection,
        ToggleBookmark,
        NextBookmark
    ]
);
pub(in crate::workspace) fn bind_keys(cx: &mut App) {
    let here = Some("TextView");
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-r", Replay, here),
        KeyBinding::new("ctrl-d", NextSelection, here),
        KeyBinding::new("ctrl-f2", ToggleBookmark, here),
        KeyBinding::new("f2", NextBookmark, here),
        KeyBinding::new("ctrl-g", Jump, here),
        KeyBinding::new("ctrl-f", FindHere, here),
        KeyBinding::new("ctrl-h", ReplaceHere, here),
        KeyBinding::new("f8", Problems, here),
        KeyBinding::new("ctrl-shift-f", FolderSearch, here),
    ]);
}
pub(super) fn button(id: &'static str, text: impl Into<SharedString>) -> Button {
    Button::new(id).compact().ghost().label(text)
}
pub(super) fn command(
    label: impl Into<SharedString>,
    view: &WeakEntity<Workspace>,
    run: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> MenuItem {
    let view = view.clone();
    MenuItem::new(label).on_click(move |_, w, cx| {
        let _ = view.update(cx, |this, cx| run(this, w, cx));
    })
}

impl Workspace {
    pub(super) fn toggle_panel(&mut self, which: Panel, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.text.as_mut() {
            t.set_panel((t.panel != Some(which)).then_some(which), w, cx);
            if matches!(t.panel, Some(Panel::Outline | Panel::Jump)) {
                w.focus(&t.query.focus_handle(cx), cx)
            } else {
                self.focus_editor(w, cx)
            }
            cx.notify()
        }
    }
    fn language(&mut self, lang: Language, w: &mut Window, cx: &mut Context<Self>) {
        if let (Some(t), Some(md)) = (&mut self.text, &self.markdown) {
            t.language = lang;
            t.data.invalidate();
            t.set_panel(lang.structured().then_some(Panel::Outline), w, cx);
            md.input
                .update(cx, |e, cx| e.set_highlighter(t.grammar(), cx));
            self.update_title(w, cx);
            self.text_changed(w, cx);
        }
    }
    fn convert_text(
        &mut self,
        enc: Option<Encoding>,
        end: Option<Ending>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(t), Some(md)) = (&mut self.text, &mut self.markdown) {
            if t.readonly() {
                return;
            }
            t.conversions.push(Conversion {
                source: md.input.read(cx).text().clone(),
                encoding: t.encoding,
                ending: t.ending,
            });
            t.undone.clear();
            if let Some(enc) = enc {
                t.encoding = enc
            } else {
                t.ending = end
            }
            md.dirty = md.recovered
                || md.input.read(cx).text() != md.saved.text.as_ref()
                || t.encoding != t.original.encoding
                || t.ending.is_some();
            self.unsaved_edits = true;
            self.update_title(w, cx);
            cx.notify()
        }
    }
    fn undo_conversion(&mut self, undo: bool, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &mut self.markdown) else {
            return;
        };
        let e = md.input.read(cx);
        if !md.input.focus_handle(cx).is_focused(w) {
            return;
        }
        let (from, to) = if undo {
            (&mut t.conversions, &mut t.undone)
        } else {
            (&mut t.undone, &mut t.conversions)
        };
        if !from.last().is_some_and(|change| &change.source == e.text()) {
            return;
        }
        let old = from.pop().unwrap();
        to.push(Conversion {
            source: old.source,
            encoding: t.encoding,
            ending: t.ending,
        });
        t.encoding = old.encoding;
        t.ending = old.ending;
        md.dirty = md.recovered
            || e.text() != md.saved.text.as_ref()
            || t.encoding != t.original.encoding
            || t.ending.is_some();
        self.unsaved_edits = true;
        self.update_title(w, cx);
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn jump_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &self.text else { return };
        let query = t.query.read(cx).value();
        let (row, col) = query.split_once(':').unwrap_or((&query, "1"));
        if let (Ok(row), Ok(col)) = (row.trim().parse::<usize>(), col.parse::<usize>()) {
            use gpui_kit::component::input::RopeExt as _;
            let source = self.markdown.as_ref().unwrap().input.read(cx).text();
            let row = row.saturating_sub(1);
            let start = source.line_start_offset(row);
            let line = source.slice_line(row).to_string();
            let p = start
                + line
                    .char_indices()
                    .nth(col.saturating_sub(1))
                    .map_or(line.len(), |p| p.0);
            self.select_text(p..p, w, cx);
        } else {
            self.locate_pointer(w, cx)
        }
    }
    fn text_status(&self, t: &Session, e: &EditorState, w: &Window, cx: &Context<Self>) -> Div {
        let encoding = cx.weak_entity();
        let language = encoding.clone();
        let ending = encoding.clone();
        let tab = encoding.clone();
        let pos = e.cursor_position();
        let size = e.indent_tab_size();
        let wide = w.viewport_size().width > px(640.);
        h_flex()
            .px_2()
            .flex_none()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_sm()
            .gap_1()
            .child(
                button(
                    "text-goto",
                    format!("行 {}，列 {}", pos.line + 1, pos.character + 1),
                )
                .on_click(cx.listener(|this, _, w, cx| this.toggle_panel(Panel::Jump, w, cx))),
            )
            .when(wide, |d| d.child(format!("{} 字节", e.text().len())))
            .child(div().flex_1())
            .when(wide, |d| {
                d.child(
                    button(
                        "indent",
                        if size.hard_tabs {
                            "Tab".into()
                        } else {
                            format!("空格 {}", size.tab_size)
                        },
                    )
                    .dropdown_menu(move |mut m, _, _| {
                        for (name, n, hard) in [
                            ("空格 2", 2, false),
                            ("空格 4", 4, false),
                            ("Tab 4", 4, true),
                        ] {
                            m = m.item(command(name, &tab, move |s, _, cx| {
                                if let Some(md) = &s.markdown {
                                    md.input.update(cx, |e, cx| {
                                        e.set_tab_size(
                                            TabSize {
                                                tab_size: n,
                                                hard_tabs: hard,
                                            },
                                            cx,
                                        )
                                    });
                                }
                            }))
                        }
                        m
                    }),
                )
            })
            .child(
                button("encoding", t.encoding.name()).dropdown_menu(move |mut m, _, _| {
                    for enc in Encoding::ALL {
                        m = m.item(command(
                            format!("按 {} 重新打开", enc.name()),
                            &encoding,
                            move |s, w, cx| s.reload_text(Some(enc), 0, w, cx),
                        ))
                    }
                    for enc in Encoding::ALL {
                        m = m.item(command(
                            format!("转换为 {}（保存时生效）", enc.name()),
                            &encoding,
                            move |s, w, cx| s.convert_text(Some(enc), None, w, cx),
                        ))
                    }
                    m
                }),
            )
            .child(
                button("endings", t.ending.map_or(t.original.eol(), Ending::name)).dropdown_menu(
                    move |mut m, _, _| {
                        for e in Ending::ALL {
                            m = m.item(command(
                                format!("统一为 {}", e.name()),
                                &ending,
                                move |s, w, cx| s.convert_text(None, Some(e), w, cx),
                            ))
                        }
                        m.item(command("撤销统一换行", &ending, |s, w, cx| {
                            s.convert_text(None, None, w, cx)
                        }))
                    },
                ),
            )
            .child(
                button("language", t.language.label()).dropdown_menu(move |mut m, w, _| {
                    m = m.max_h(w.viewport_size().height - px(100.));
                    for &lang in Language::ALL {
                        m = m.item(command(lang.label(), &language, move |s, w, cx| {
                            s.language(lang, w, cx)
                        }))
                    }
                    m
                }),
            )
    }
    pub(in crate::workspace) fn text_view(&self, w: &Window, cx: &Context<Self>) -> Div {
        let md = self.markdown.as_ref().unwrap();
        let t = self.text.as_ref().unwrap();
        let view = cx.weak_entity();
        let trace = cx.weak_entity();
        let input_id = md.input.entity_id();
        let commandbar = h_flex()
            .px_2()
            .py_1()
            .gap_1()
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(button("text-file", "文件").dropdown_menu(move |m, _, _| {
                m.item(command("新建文本", &view, |_, _, cx| open_new(cx)))
                    .item(command("新建 JSON", &view, |_, _, cx| {
                        super::structure::open_copy("{}\n".into(), Language::Json, cx)
                    }))
                    .item(command("新建 YAML", &view, |_, _, cx| {
                        super::structure::open_copy("---\n".into(), Language::Yaml, cx)
                    }))
                    .item(command("打开…", &view, |s, w, cx| {
                        s.open_document(&super::super::OpenDocument, w, cx)
                    }))
                    .item(command("按原文打开…", &view, |_, _, cx| {
                        let files = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: true,
                            prompt: Some("按原文打开".into()),
                        });
                        cx.spawn(async move |_, cx| {
                            if let Ok(Ok(Some(files))) = files.await {
                                cx.update(|cx| {
                                    for file in files {
                                        open_raw(file, cx)
                                    }
                                });
                            }
                        })
                        .detach()
                    }))
                    .item(command("保存", &view, |s, w, cx| s.save(None, w, cx)))
                    .item(command("另存为…", &view, |s, w, cx| {
                        s.choose_save_path(None, w, cx)
                    }))
                    .item(command("从磁盘重新读取", &view, |s, w, cx| {
                        s.reload_text(None, 0, w, cx)
                    }))
            }))
            .child(
                button("text-search", "查找")
                    .on_click(cx.listener(|s, _, w, cx| s.search_source(false, w, cx))),
            )
            .child(
                button("text-outline", "结构")
                    .on_click(cx.listener(|s, _, w, cx| s.toggle_panel(Panel::Outline, w, cx))),
            )
            .child(self.commands_menu(t, cx))
            .child(self.project_menu(cx))
            .when(t.follow.is_some(), |d| d.child("跟随中"))
            .child(self.structure_menu(t, cx))
            .when(t.language.data(), |bar| {
                bar.child(
                    button("grid", "网格").on_click(cx.listener(|s, _, w, cx| s.show_grid(w, cx))),
                )
            })
            .child(div().flex_1())
            .child(
                button("text-wrap", if t.wrap { "自动换行" } else { "不换行" }).on_click(
                    cx.listener(|s, _, w, cx| {
                        if let (Some(t), Some(md)) = (&mut s.text, &s.markdown) {
                            t.wrap = !t.wrap;
                            md.input.update(cx, |e, cx| e.set_soft_wrap(t.wrap, w, cx));
                            cx.notify()
                        }
                    }),
                ),
            );
        let mut body = v_flex()
            .key_context("TextView")
            .capture_action(
                cx.listener(|s, _: &gpui_kit::component::input::Undo, w, cx| {
                    s.undo_conversion(true, w, cx)
                }),
            )
            .capture_action(
                cx.listener(|s, _: &gpui_kit::component::input::Redo, w, cx| {
                    s.undo_conversion(false, w, cx)
                }),
            )
            .flex_1()
            .min_h_0()
            .size_full()
            .on_action(cx.listener(|s, _: &Replay, w, cx| s.replay(w, cx)))
            .on_action(cx.listener(|s, _: &NextSelection, _, cx| s.next_selection(cx)))
            .on_action(cx.listener(|s, _: &ToggleBookmark, _, cx| s.bookmark(cx)))
            .on_action(cx.listener(|s, _: &NextBookmark, w, cx| s.next_bookmark(w, cx)))
            .on_action(cx.listener(|s, _: &Problems, w, cx| s.next_issue(w, cx)))
            .on_action(cx.listener(|s, _: &Jump, w, cx| s.toggle_panel(Panel::Jump, w, cx)))
            .on_action(cx.listener(|s, _: &FindHere, w, cx| s.search_source(false, w, cx)))
            .on_action(cx.listener(|s, _: &ReplaceHere, w, cx| s.search_source(true, w, cx)))
            .on_action(cx.listener(|s, _: &FolderSearch, w, cx| s.choose_project(w, cx)))
            .child(commandbar)
            .children(self.project_bar(cx));
        if let Some(message) = &t.original.warning {
            let encoding = t.encoding;
            body = body.child(
                h_flex()
                    .px_2()
                    .text_sm()
                    .bg(cx.theme().muted)
                    .child(message.clone())
                    .when_some(t.page, |bar, p| {
                        let previous = t
                            .previous_pages
                            .last()
                            .copied()
                            .unwrap_or_else(|| p.start.saturating_sub(kernova_text::PAGE));
                        bar.child(button("previous-page", "上一块").on_click(cx.listener(
                            move |s, _, w, cx| s.reload_text(Some(encoding), previous, w, cx),
                        )))
                        .child(button("next-page", "下一块").on_click(cx.listener(
                            move |s, _, w, cx| {
                                if p.end < p.total {
                                    s.reload_text(Some(encoding), p.end, w, cx)
                                }
                            },
                        )))
                    }),
            )
        }
        if matches!(t.panel, Some(Panel::Outline | Panel::Jump)) {
            body = body.child(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&t.query)))
                    .child(
                        button("locate", "定位")
                            .on_click(cx.listener(|s, _, w, cx| s.jump_text(w, cx))),
                    )
                    .child(
                        button("dismiss-panel", "关闭").on_click(cx.listener(|s, _, w, cx| {
                            if let Some(t) = &mut s.text {
                                t.panel = None
                            };
                            s.focus_editor(w, cx);
                            cx.notify()
                        })),
                    ),
            )
        }
        body = body
            .children(self.structure_side(t, w, cx, true))
            .children(self.inspector(t, w, cx))
            .children(self.data_bar(t, cx));
        body.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .size_full()
                .children(self.structure_side(t, w, cx, false))
                .children(self.data_side(t, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(
                            Editor::new(&md.input)
                                .aria_label("原文编辑器")
                                .readonly(t.readonly())
                                .size_full(),
                        )
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, _, cx| {
                                    if let Some(entity) = trace.upgrade()
                                        && let Some(md) = &entity.read(cx).markdown
                                        && md.input.entity_id() == input_id
                                    {
                                        md.trace_source_paint();
                                    }
                                },
                            )
                            .absolute()
                            .size_0(),
                        ),
                )
                .children(self.split_editor(w, cx)),
        )
        .child(self.text_status(t, md.input.read(cx), w, cx))
    }
}
