use super::*;
use kernova_text::{Index, notes::Region};
use neo_ui::Button;
pub(super) struct Section {
    region: Region,
    index: Index,
}
impl Workspace {
    pub(super) fn scan_notes(&mut self, cx: &mut Context<Self>) {
        let buffers = self.buffers(cx);
        let Some(p) = &mut self.project else { return };
        if p.committing {
            return;
        }
        let Some(root) = p.root.clone() else { return };
        let opened = buffers
            .into_iter()
            .filter(|(path, _)| path.starts_with(&root))
            .map(|(path, e)| (path, e.read(cx).text().clone()))
            .collect::<Vec<_>>();
        p.page = Page::Notes;
        let wiki = p.wiki(cx);
        let token = p.token();
        let cancel = token.clone();
        let task = cx.background_spawn(async move {
            let opened = opened
                .into_iter()
                .map(|(path, rope)| (path, rope.to_string()))
                .collect();
            notes::library(&root, &opened, wiki, &cancel, |text| {
                kernova_markdown::writing::Index::parse(text)
                    .headings
                    .into_iter()
                    .map(|h| (h.anchor, h.offset))
                    .collect()
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let Some(p) = &mut s.project else { return };
                if !p.accept(&token) {
                    return;
                }
                match result {
                    Ok(notes) => {
                        p.notes = notes;
                        p.status = format!("{} 篇笔记", p.notes.len())
                    }
                    Err(e) => p.status = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub(in crate::workspace) fn note_regions(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(md)) = (&mut self.project, &self.markdown) else {
            return;
        };
        let rope = md.input.read(cx).text().clone();
        let revision = md.revision;
        if p.committing {
            return;
        }
        p.page = Page::Fields;
        p.selection = None;
        let token = p.token();
        let task = cx.background_spawn(async move {
            let s = rope.to_string();
            notes::regions(&s)
                .into_iter()
                .take(300)
                .map(|region| {
                    let index = kernova_text::analyze(region.lang, &s[region.at.clone()], true);
                    Section { region, index }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let output = task.await;
            let _ = this.update(cx, |s, cx| {
                let (Some(p), Some(md)) = (&mut s.project, &s.markdown) else {
                    return;
                };
                if !p.accept(&token) || md.revision != revision {
                    return;
                }
                p.regions = output;
                p.status = format!("{} 个属性区或代码围栏", p.regions.len());
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn field_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(md)) = (&self.project, &self.markdown) else {
            return;
        };
        let Some((section, id, revision)) = p.selection else {
            return;
        };
        if md.revision != revision {
            return;
        }
        let Some(section) = p.regions.get(section) else {
            return;
        };
        let r = &section.region;
        let s = md.input.read(cx).value();
        let value = p.fields()[1].read(cx).value();
        match section.index.edit(&s[r.at.clone()], r.lang, id, &value) {
            Ok((a, v)) => {
                self.edit_text(vec![(r.at.start + a.start..r.at.start + a.end, v)], w, cx)
            }
            Err(e) => self.notify(Toast::warning(e.to_string()), w, cx),
        }
    }
    pub(in crate::workspace) fn insert_note_toc(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &self.markdown else { return };
        let input = md.input.read(cx);
        let toc = kernova_markdown::writing::Index::parse(&input.value())
            .headings
            .into_iter()
            .map(|h| {
                format!(
                    "{}- [{}](#{})\n",
                    "  ".repeat(usize::from(h.depth.saturating_sub(1))),
                    h.title.replace(']', "\\]"),
                    h.anchor
                )
            })
            .collect::<String>();
        if !toc.is_empty() {
            self.edit_text(vec![(input.selected_range(), format!("\n{toc}\n"))], w, cx)
        }
    }
    pub(in crate::workspace) fn export_deck(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &self.markdown else { return };
        let rope = md.input.read(cx).text().clone();
        let name = self.display_name();
        self.export_copy(
            "演示文稿副本.pptx",
            move |path| {
                use kernova_format::presentation::{PresentationFormat, save};
                let deck = deck(&name, &rope.to_string())?;
                save(path, PresentationFormat::Pptx, &deck)?;
                Ok(())
            },
            w,
            cx,
        )
    }
    fn note_list(&self, p: &Project, cx: &Context<Self>) -> Div {
        let mut list = v_flex();
        let file = self.file.as_ref().map(|f| canonical(&f.path));
        let filter = p.fields()[0].read(cx).value().to_lowercase();
        let root = p.root.as_deref().unwrap_or(Path::new(""));
        for (i, n) in p
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.path.to_string_lossy().to_lowercase().contains(&filter))
            .take(150)
        {
            let path = n.path.clone();
            let current = Some(&path) == file.as_ref();
            let back = n.links.iter().any(|l| Some(&l.target) == file.as_ref()) && !current;
            let label = format!(
                "{}{}",
                if back { "↩ 反向链接  " } else { "" },
                path.strip_prefix(root).unwrap_or(&path).display()
            );
            list = list.child(
                div()
                    .id(("note", i))
                    .py_1()
                    .cursor_pointer()
                    .text_color(cx.theme().primary)
                    .child(label)
                    .on_click(move |_, _, cx| {
                        if !current {
                            crate::workbook::open_file(path.clone(), cx)
                        }
                    }),
            );
            for (j, link) in n.links.iter().enumerate() {
                let missing = !link.target.exists()
                    || !link.anchor.is_empty()
                        && p.notes
                            .iter()
                            .find(|note| note.path == link.target)
                            .is_some_and(|note| {
                                !note
                                    .headings
                                    .iter()
                                    .any(|(h, _)| h == &link.anchor.to_lowercase())
                            });
                if missing || current {
                    let r = link.range.clone();
                    let target = link.target.clone();
                    let anchor = link.anchor.clone();
                    list = list.child(
                        div()
                            .id(("note-link", i * 100000 + j))
                            .pl_3()
                            .cursor_pointer()
                            .text_color(if missing {
                                cx.theme().danger
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(format!(
                                "{} {} #{}",
                                if missing { "失效" } else { "→" },
                                link.target
                                    .strip_prefix(root)
                                    .unwrap_or(&link.target)
                                    .display(),
                                link.anchor
                            ))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if missing && current {
                                    s.select_text(r.clone(), w, cx)
                                } else if !missing
                                    && Language::detect(&target) == Language::Markdown
                                {
                                    if current
                                        && !anchor.is_empty()
                                        && s.file
                                            .as_ref()
                                            .is_some_and(|f| canonical(&f.path) == target)
                                    {
                                        s.markdown_link(&format!("#{anchor}"), w, cx)
                                    } else {
                                        let path = target.clone();
                                        let anchor =
                                            (!anchor.is_empty()).then(|| anchor.to_lowercase());
                                        let window = crate::workspace::open_window(cx);
                                        cx.spawn(async move |_, cx| {
                                            let (handle, view) = window.await?;
                                            handle.update(cx, |_, w, cx| {
                                                view.update(cx, |s, cx| {
                                                    s.load_at(path, anchor, w, cx)
                                                })
                                            })
                                        })
                                        .detach_and_log_err(cx)
                                    }
                                }
                            })),
                    )
                }
            }
        }
        list
    }
    fn section_list(&self, p: &Project, cx: &Context<Self>) -> Div {
        let mut list = v_flex();
        let Some(md) = &self.markdown else {
            return list;
        };
        let revision = md.revision;
        for (n, sec) in p.regions.iter().enumerate() {
            let start = sec.region.at.start;
            list = list.child(
                div()
                    .text_color(cx.theme().primary)
                    .child(sec.region.label.clone()),
            );
            for (j, issue) in sec.index.issues.iter().enumerate().take(20) {
                let pos = start + issue.at;
                list = list.child(
                    div()
                        .id(("code-error", n * 100 + j))
                        .cursor_pointer()
                        .text_color(cx.theme().danger)
                        .child(issue.message.clone())
                        .on_click(cx.listener(move |s, _, w, cx| s.select_text(pos..pos, w, cx))),
                )
            }
            for (i, e) in sec.index.entries.iter().enumerate().take(100) {
                let range = start + e.value.start..start + e.value.end;
                let editable = !sec.index.blocked && e.inline;
                list = list.child(
                    div()
                        .id(("note-field", n * 1000 + i))
                        .py_1()
                        .pl_3()
                        .cursor_pointer()
                        .child(format!("{}（{}）", e.path, e.kind.name()))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            let (Some(p), Some(md)) = (&mut s.project, &s.markdown) else {
                                return;
                            };
                            if md.revision != revision {
                                return;
                            }
                            if editable {
                                let source = md.input.read(cx).value();
                                let raw = &source[range.clone()];
                                p.fields()[1].update(cx, |e, cx| {
                                    e.set_value(
                                        kernova_text::unquote(raw).unwrap_or_default(),
                                        w,
                                        cx,
                                    )
                                });
                                p.selection = Some((n, i, revision))
                            } else {
                                p.selection = None
                            }
                            s.select_text(range.clone(), w, cx);
                            cx.notify()
                        })),
                )
            }
        }
        list
    }
    pub(in crate::workspace) fn project_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.project.as_ref()?;
        if p.page == Page::Hidden {
            return None;
        }
        let fields = p.fields();
        let wiki = p.wiki(cx);
        let weak = cx.weak_entity();
        let q = p.query.clone();
        let mut top = h_flex()
            .flex_wrap()
            .gap_1()
            .child(
                button("folder", "文件夹…")
                    .on_click(cx.listener(|s, _, w, cx| s.choose_project(w, cx))),
            )
            .child(
                button("all-search", "搜索").on_click(cx.listener(|s, _, _, cx| {
                    if let Some(p) = &mut s.project {
                        p.page = Page::Search;
                        cx.notify()
                    }
                })),
            )
            .when(p.root.is_some(), |bar| {
                bar.child(
                    button("library", "笔记库")
                        .on_click(cx.listener(|s, _, _, cx| s.scan_notes(cx))),
                )
                .child(
                    button("wiki", if wiki { "Wiki 已开" } else { "Wiki 已关" }).on_click(
                        cx.listener(|s, _, _, cx| {
                            if let Some(root) = s.project.as_ref().and_then(|p| p.root.clone()) {
                                crate::state::update(cx, |state| {
                                    if state.wiki_libraries.contains(&root) {
                                        state.wiki_libraries.retain(|r| r != &root)
                                    } else {
                                        state.wiki_libraries.push(root)
                                    }
                                });
                                if let Some(p) = &mut s.project {
                                    p.invalidate_preview(cx);
                                }
                                s.scan_notes(cx)
                            }
                        }),
                    ),
                )
            })
            .when(self.text.is_none(), |bar| {
                bar.child(
                    button("note-regions", "刷新属性")
                        .on_click(cx.listener(|s, _, w, cx| s.note_regions(w, cx))),
                )
            })
            .child(div().flex_1().truncate().child(p.status.clone()))
            .when(p.token.is_some(), |bar| {
                bar.child(
                    button("cancel-scan", "取消").on_click(cx.listener(|s, _, _, cx| {
                        if let Some(p) = &mut s.project {
                            if let Some(t) = &p.token {
                                t.store(true, Ordering::Relaxed)
                            }
                            cx.notify()
                        }
                    })),
                )
            })
            .child(
                button("hide-project", "关闭").on_click(cx.listener(|s, _, _, cx| {
                    if let Some(p) = &mut s.project {
                        p.page = Page::Hidden;
                        cx.notify()
                    }
                })),
            );
        if let Some(path) = &p.root {
            top = top.child(div().truncate().child(path.display().to_string()))
        }
        let mut body = v_flex()
            .text_sm()
            .px_2()
            .py_1()
            .bg(cx.theme().muted)
            .gap_1()
            .child(top);
        let field = |i: usize| div().min_w(px(100.)).flex_1().child(Input::new(&fields[i]));
        let mut results = v_flex()
            .id("results")
            .overflow_y_scroll()
            .max_h(px(180.))
            .gap_1();
        match p.page {
            Page::Hidden => return None,
            Page::Fields => {
                if p.selection.is_some() {
                    body = body.child(
                        h_flex().child(field(1)).child(
                            button("set-field", "应用属性")
                                .on_click(cx.listener(|s, _, w, cx| s.field_edit(w, cx))),
                        ),
                    )
                }
                results = results.child(self.section_list(p, cx));
            }
            Page::Notes => {
                body = body.child(field(0));
                results = results.child(self.note_list(p, cx))
            }
            Page::Search => {
                let options = button(
                    "query-mode",
                    match q.mode {
                        Mode::Literal => "普通",
                        Mode::Escape => "转义",
                        Mode::Regex => "正则",
                    },
                )
                .dropdown_menu(move |mut m, _, _| {
                    for (label, mode) in [
                        ("普通", Mode::Literal),
                        ("转义", Mode::Escape),
                        ("正则", Mode::Regex),
                    ] {
                        m = m.item(command(label, &weak, move |s, _, cx| {
                            if let Some(p) = &mut s.project {
                                p.query.mode = mode;
                                p.invalidate_preview(cx);
                                cx.notify()
                            }
                        }))
                    }
                    m.item(command(
                        if q.whole { "取消整词" } else { "整词" },
                        &weak,
                        |s, _, cx| {
                            if let Some(p) = &mut s.project {
                                p.query.whole = !p.query.whole;
                                p.invalidate_preview(cx);
                                cx.notify()
                            }
                        },
                    ))
                    .item(command(
                        if q.case {
                            "忽略大小写"
                        } else {
                            "区分大小写"
                        },
                        &weak,
                        |s, _, cx| {
                            if let Some(p) = &mut s.project {
                                p.query.case = !p.query.case;
                                p.invalidate_preview(cx);
                                cx.notify()
                            }
                        },
                    ))
                });
                body = body
                    .child(
                        h_flex()
                            .gap_1()
                            .child(options)
                            .child(field(0))
                            .child(field(1))
                            .child(field(2)),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_wrap()
                            .child(
                                button("selection-replace", "仅替换选区").on_click(
                                    cx.listener(|s, _, w, cx| s.replace_selection(w, cx)),
                                ),
                            )
                            .child(button("open-search", "已打开文件").on_click(
                                cx.listener(|s, _, _, cx| s.search_project(false, false, cx)),
                            ))
                            .child(button("dir-search", "搜索目录").on_click(
                                cx.listener(|s, _, _, cx| s.search_project(true, false, cx)),
                            ))
                            .child(button("plan-move", "移动与修链预览").on_click(
                                cx.listener(|s, _, _, cx| s.search_project(true, true, cx)),
                            ))
                            .when(!p.batch.files.is_empty() || p.movement.is_some(), |bar| {
                                bar.child(button("apply-files", "确认所选更改").on_click(
                                    cx.listener(|s, _, w, cx| s.commit_project(false, w, cx)),
                                ))
                            })
                            .when(!p.undo.files.is_empty() || p.undo_move.is_some(), |bar| {
                                bar.child(button("undo-files", "回滚上批替换").on_click(
                                    cx.listener(|s, _, w, cx| s.commit_project(true, w, cx)),
                                ))
                            }),
                    );
                if let Some((from, to, _)) = &p.movement {
                    results = results.child(format!("移动 {} → {}", from.display(), to.display()))
                }
                for msg in &p.batch.messages {
                    results = results.child(msg.clone())
                }
                for (i, f) in p.batch.files.iter().enumerate() {
                    let path = f.path.clone();
                    results = results
                        .child(
                            h_flex()
                                .child(
                                    Button::new(("exclude", i))
                                        .disabled(p.movement.is_some())
                                        .ghost()
                                        .compact()
                                        .label(if f.enabled { "☑" } else { "☐" })
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            if let Some(item) = s
                                                .project
                                                .as_mut()
                                                .and_then(|p| p.batch.files.get_mut(i))
                                            {
                                                item.enabled = !item.enabled;
                                                cx.notify()
                                            }
                                        })),
                                )
                                .child(
                                    Button::new(("open-result", i))
                                        .ghost()
                                        .compact()
                                        .label(format!("{}（{} 处）", path.display(), f.count))
                                        .on_click(move |_, _, cx| {
                                            crate::workbook::open_file(path.clone(), cx)
                                        }),
                                ),
                        )
                        .child(div().px_2().child(f.diff.clone()))
                }
            }
        }
        Some(body.child(results).into_any_element())
    }
}
fn deck(name: &str, source: &str) -> anyhow::Result<kernova_slides::Presentation> {
    use kernova_slides::{Layout, Origin, Presentation};
    let mut deck = Presentation::new();
    let idx = kernova_markdown::writing::Index::parse(source);
    let mut starts: Vec<_> = idx
        .headings
        .iter()
        .filter(|h| h.depth <= 2)
        .map(|h| (h.offset, h.title.as_str()))
        .collect();
    if starts.is_empty() || !source[idx.body..starts[0].0].trim().is_empty() {
        starts.insert(0, (idx.body, name))
    }
    deck.edit(Origin::System, |tx| {
        for (n, &(start, title)) in starts.iter().enumerate() {
            let end = starts.get(n + 1).map_or(source.len(), |e| e.0);
            let raw = &source[start..end];
            let body = if raw.starts_with('#') {
                raw.split_once('\n').map_or("", |p| p.1)
            } else {
                raw
            };
            let id = tx.add_slide(n, Layout::TitleAndContent)?;
            let shapes = &tx.presentation().slide(id).unwrap().shapes;
            let (head, text) = (shapes[0].id, shapes[1].id);
            tx.set_text(head, title)?;
            tx.set_text(text, body.trim())?;
            tx.set_notes(
                id,
                &format!(
                    "{} 第 {} 行\n{}",
                    name,
                    1 + source[..start].matches('\n').count(),
                    raw
                ),
            )?;
        }
        Ok(())
    })?;
    Ok(deck)
}

#[cfg(test)]
mod tests {
    use kernova_format::presentation::{PresentationFormat, open, save};

    #[test]
    fn markdown_slides_reopen_with_source_lines_and_notes() {
        let source = "---\ntitle: 日程\n---\n# 开始\n报价 00123\n## 交付\n[项目](项目.md)\n";
        let deck = super::deck("周报.md", source).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("周报.pptx");
        save(&path, PresentationFormat::Pptx, &deck).unwrap();
        let (_, read) = open(&path).unwrap();
        let slides = read.presentation.slides();
        assert_eq!(slides.len(), 2);
        assert!(slides[0].notes.contains("周报.md 第 4 行"));
        assert!(slides[0].notes.contains("报价 00123"));
        assert!(slides[1].notes.contains("[项目](项目.md)"));
    }
}
