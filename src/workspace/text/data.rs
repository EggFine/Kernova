use super::{
    view::{button, command},
    *,
};
use gpui_kit::{
    base::TestSupportExt as _,
    component::{ActiveTheme as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
};
use kernova_text::{
    grid::{Grid, quote_cell},
    search::{Hit, Query},
};
use neo_ui::{DropdownMenu as _, Input};
use std::sync::atomic::{AtomicBool, Ordering};

const ROWS: usize = 80;
const COLUMNS: usize = 6;

#[derive(Default)]
pub(super) struct Data {
    grid: Option<Arc<Grid>>,
    refresh: Option<Task<()>>,
    separator: Option<char>,
    cell: Option<(usize, usize)>,
    hits: Vec<Hit>,
    did_search: bool,
    cancel: Option<Arc<AtomicBool>>,
    offset: usize,
    first_column: usize,
}
impl Data {
    pub(super) fn invalidate(&mut self) {
        self.cell = None;
        self.refresh = None;
        self.grid = None;
        self.hits.clear();
        self.did_search = false;
        self.stop()
    }
    fn turn_page(&mut self, offset: usize, first_column: usize) {
        self.cell = None;
        self.offset = offset;
        self.first_column = first_column;
    }
    pub(super) fn query_changed(&mut self, filter: &str) {
        let col = Grid::filter_parts(filter).0.unwrap_or_default();
        self.turn_page(0, col / COLUMNS * COLUMNS);
        self.hits.clear();
        self.did_search = false;
        self.stop();
    }
    fn stop(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Relaxed)
        }
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        self.stop()
    }
}
impl Workspace {
    pub(super) fn show_grid(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.refresh_grid(false, w, cx)
    }
    pub(super) fn refresh_grid(&mut self, automatic: bool, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &self.markdown) else {
            return;
        };
        if t.readonly() {
            self.toggle_panel(Panel::Filter, w, cx);
            return;
        }
        let e = md.input.read(cx);
        let src = e.text().clone();
        let lang = t.language;
        let sep = t
            .data
            .separator
            .unwrap_or(if lang == Language::Tsv { '\t' } else { ',' });
        let input = md.input.clone();
        let revision = md.revision;
        t.data.invalidate();
        if t.panel != Some(Panel::Data) {
            t.query.update(cx, |q, cx| q.set_value("", w, cx));
            t.data.turn_page(0, 0);
        }
        t.set_panel(Some(Panel::Data), w, cx);
        cx.notify();
        t.data.refresh = Some(cx.spawn_in(w, async move |this, cx| {
            if automatic {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
            }
            let result = cx
                .background_spawn(async move { Grid::parse(&src.to_string(), lang, sep) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if s.markdown
                    .as_ref()
                    .is_none_or(|m| m.input != input || m.revision != revision)
                {
                    return;
                }
                match result {
                    Ok(grid) => {
                        if let Some(t) = &mut s.text {
                            t.data.grid = Some(Arc::new(grid));
                            cx.notify()
                        }
                    }
                    Err(e) if !automatic => s.notify(Toast::warning(e.to_string()), w, cx),
                    Err(_) => {}
                }
            });
        }));
    }
    fn stream_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(f)) = (&mut self.text, &self.file) else {
            return;
        };
        if t.data.cancel.is_some() {
            t.data.stop();
            cx.notify();
            return;
        }
        let q = Query {
            pattern: t.query.read(cx).value().into(),
            ..Default::default()
        };
        let enc = t.encoding;
        let path = f.path.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        t.data.cancel = Some(cancel.clone());
        cx.notify();
        let task = cx
            .background_spawn(async move { kernova_text::search::stream(&path, &q, enc, &token) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                let Some(t) = &mut s.text else { return };
                if !t
                    .data
                    .cancel
                    .as_ref()
                    .is_some_and(|c| Arc::ptr_eq(c, &cancel))
                {
                    return;
                }
                t.data.stop();
                match result {
                    Ok(hits) => {
                        t.data.hits = hits;
                        t.data.did_search = true;
                        t.data.offset = 0;
                    }
                    Err(e) => s.notify(Toast::warning(e.to_string()), w, cx),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn select_result(
        &mut self,
        line: usize,
        at: Option<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::input::RopeExt as _;
        let (Some(t), Some(md)) = (&self.text, &self.markdown) else {
            return;
        };
        if let Some(at) = at
            && t.page.is_some()
        {
            self.reload_text(Some(t.encoding), at, w, cx);
        } else {
            let text = md.input.read(cx).text();
            self.select_text(
                text.line_start_offset(line)..text.line_end_offset(line),
                w,
                cx,
            );
        }
    }
    fn export_grid(&mut self, book: bool, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&self.text, &self.markdown) else {
            return;
        };
        let Some(g) = &t.data.grid else { return };
        let selection = md.input.read(cx).selected_range();
        let rows = g.selected_records(
            &t.query.read(cx).value(),
            selection,
            md.input.read(cx).text().len(),
        );
        if book {
            self.export_copy(
                "数据副本.xlsx",
                move |path| {
                    use kernova_format::workbook::{self, WorkbookFormat};
                    workbook::save(path, WorkbookFormat::Xlsx, &workbook_copy(rows))?;
                    Ok(())
                },
                w,
                cx,
            )
        } else {
            let text = rows
                .into_iter()
                .map(|row| {
                    row.iter()
                        .map(|s| quote_cell(s, ',', false))
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect::<Vec<_>>()
                .join("\n");
            super::structure::open_copy(text, Language::Csv, cx)
        }
    }
    pub(in crate::workspace) fn export_copy(
        &mut self,
        name: &str,
        save: impl FnOnce(&Path) -> anyhow::Result<()> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = self
            .file
            .as_ref()
            .and_then(|f| f.path.parent().map(Path::to_path_buf))
            .unwrap_or_else(super::super::default_directory);
        let path = cx.prompt_for_new_path(&dir, Some(name));
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let result = cx
                .background_spawn(async move {
                    anyhow::ensure!(!path.exists(), "请选择新的副本文件名");
                    save(&path)?;
                    Ok::<_, anyhow::Error>(path)
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| match result {
                Ok(p) => {
                    s.remember_recent(&p, cx);
                    s.notify(Toast::info(format!("副本已保存至 {}", p.display())), w, cx)
                }
                Err(e) => s.notify(Toast::error(e.to_string()), w, cx),
            });
        })
        .detach()
    }
    fn set_cell(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&self.text, &self.markdown) else {
            return;
        };
        if let (Some(grid), Some((i, j))) = (&t.data.grid, t.data.cell) {
            match grid.set(&md.input.read(cx).value(), i, j, &t.value.read(cx).value()) {
                Ok(edit) => self.edit_text(vec![edit], w, cx),
                Err(e) => self.notify(Toast::warning(e.to_string()), w, cx),
            }
        }
    }
    pub(super) fn data_bar(&self, t: &Session, cx: &Context<Self>) -> Option<Div> {
        let grid = t.panel == Some(Panel::Data);
        if !grid && t.panel != Some(Panel::Filter) {
            return None;
        }
        let weak = cx.weak_entity();
        let side = if grid { "筛选" } else { "过滤行" };
        Some(
            h_flex()
                .flex_wrap()
                .gap_1()
                .px_2()
                .py_1()
                .text_sm()
                .child(side)
                .child(div().flex_1().min_w(px(90.)).child(Input::new(&t.query)))
                .when(grid, |bar| {
                    bar.child(
                        button("parse-grid", "刷新网格")
                            .on_click(cx.listener(|s, _, w, cx| s.show_grid(w, cx))),
                    )
                    .child(
                        button("delimiter", "分隔符").dropdown_menu(move |mut m, _, _| {
                            for sep in [',', '\t', ';', '|'] {
                                m = m.item(command(
                                    if sep == '\t' {
                                        "Tab".to_owned()
                                    } else {
                                        sep.to_string()
                                    },
                                    &weak,
                                    move |s, w, cx| {
                                        if let Some(t) = &mut s.text {
                                            t.data.separator = Some(sep);
                                            s.show_grid(w, cx)
                                        }
                                    },
                                ))
                            }
                            m
                        }),
                    )
                    .when(
                        t.data.cell.is_some()
                            && t.data.grid.as_ref().is_some_and(|g| g.separator.is_some()),
                        |bar| {
                            bar.child(div().w(px(140.)).child(Input::new(&t.value)))
                                .child(
                                    button("cell-edit", "写回")
                                        .on_click(cx.listener(|s, _, w, cx| s.set_cell(w, cx))),
                                )
                        },
                    )
                    .child(
                        button("as-csv", "CSV 副本")
                            .on_click(cx.listener(|s, _, w, cx| s.export_grid(false, w, cx))),
                    )
                    .child(
                        button("as-book", "工作簿副本")
                            .on_click(cx.listener(|s, _, w, cx| s.export_grid(true, w, cx))),
                    )
                })
                .when(!grid, |bar| {
                    bar.child(
                        button("mark-matches", "标记匹配行")
                            .on_click(cx.listener(|s, _, _, cx| s.mark_matches(cx))),
                    )
                    .child(button("copy-matches", "复制匹配行").on_click(cx.listener(
                        |s, _, _, cx| {
                            if let (Some(t), Some(md)) = (&s.text, &s.markdown) {
                                let q = t.query.read(cx).value();
                                let v = md
                                    .input
                                    .read(cx)
                                    .value()
                                    .lines()
                                    .filter(|l| l.contains(&*q))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                cx.write_to_clipboard(ClipboardItem::new_string(v))
                            }
                        },
                    )))
                    .child(
                        button(
                            "scan",
                            if t.data.cancel.is_some() {
                                "取消"
                            } else {
                                "搜索磁盘全文"
                            },
                        )
                        .on_click(cx.listener(|s, _, w, cx| s.stream_search(w, cx))),
                    )
                })
                .child(
                    button("hide-grid", "关闭").on_click(cx.listener(|s, _, _, cx| {
                        if let Some(t) = &mut s.text {
                            t.panel = None;
                            t.data.stop()
                        }
                        cx.notify()
                    })),
                ),
        )
    }
    pub(super) fn data_side(&self, t: &Session, cx: &Context<Self>) -> Option<AnyElement> {
        let q = t.query.read(cx).value();
        let mut list = v_flex()
            .id("records")
            .overflow_scroll()
            .w(relative(0.46))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .text_sm();
        if t.panel == Some(Panel::Data) {
            let g = t.data.grid.as_ref()?;
            let first = t
                .data
                .first_column
                .min(g.width.saturating_sub(1) / COLUMNS * COLUMNS);
            let end = (first + COLUMNS).min(g.width);
            let offset = t.data.offset;
            let mut matches = g.matching_rows(&q).skip(offset);
            let rows = matches.by_ref().take(ROWS).collect::<Vec<_>>();
            let more = matches.next().is_some();
            let page = |id, title, row, col| {
                button(id, title).on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(t) = &mut s.text {
                        t.data.turn_page(row, col);
                        cx.notify()
                    }
                }))
            };
            if g.width > COLUMNS || offset > 0 || more {
                list = list.child(
                    h_flex()
                        .flex_none()
                        .flex_wrap()
                        .when(offset > 0, |bar| {
                            bar.child(page(
                                "rows-prev",
                                "上一页",
                                offset.saturating_sub(ROWS),
                                first,
                            ))
                        })
                        .when(more, |bar| {
                            bar.child(page("rows-next", "下一页", offset + ROWS, first))
                        })
                        .when(first > 0, |bar| {
                            bar.child(page(
                                "columns-prev",
                                "前几列",
                                offset,
                                first.saturating_sub(COLUMNS),
                            ))
                        })
                        .when(g.width > COLUMNS, |bar| {
                            bar.child(format!("列 {}–{} / {}", first + 1, end, g.width))
                        })
                        .when(end < g.width, |bar| {
                            bar.child(page("columns-next", "后几列", offset, end))
                        }),
                );
            }
            if rows.is_empty() {
                list = list.child("没有匹配的记录")
            } else {
                list = list.child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .children((first..end).map(|col| {
                            let name = g
                                .keys
                                .get(col)
                                .cloned()
                                .unwrap_or_else(|| format!("第 {} 列", col + 1));
                            div().w(px(130.)).flex_none().truncate().child(name)
                        })),
                )
            }
            for (i, row) in rows {
                list = list.child(
                    h_flex().flex_none().gap_1().children(
                        row.iter()
                            .enumerate()
                            .skip(first)
                            .take(COLUMNS)
                            .map(|(j, c)| {
                                let snapshot = Arc::downgrade(g);
                                let val = c.text.chars().take(160).collect::<String>();
                                let selected = t.data.cell == Some((i, j));
                                div()
                                    .id(("cell", i * 16384 + j))
                                    .test_support()
                                    .cursor_pointer()
                                    .w(px(130.))
                                    .flex_none()
                                    .px_1()
                                    .py_1()
                                    .truncate()
                                    .bg(if selected {
                                        cx.theme().primary.opacity(0.13)
                                    } else {
                                        cx.theme().muted
                                    })
                                    .child(val)
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        let Some(t) = &mut s.text else { return };
                                        let Some(grid) = t.data.grid.as_ref().filter(|current| {
                                            Arc::as_ptr(current) == snapshot.as_ptr()
                                        }) else {
                                            return;
                                        };
                                        let c = &grid.rows[i][j];
                                        let r = c.span.clone();
                                        // Never populate a one-line input with a truncated or multiline value.
                                        let writable = grid.separator.is_some()
                                            && c.text.len() <= 65536
                                            && !c.text.contains(['\r', '\n']);
                                        t.data.cell = writable.then_some((i, j));
                                        if writable {
                                            t.value.update(cx, |e, cx| {
                                                e.set_value(c.text.clone(), w, cx)
                                            });
                                        } else if grid.separator.is_some() {
                                            s.notify(
                                                Toast::info("多行或超长字段请在原文中编辑"),
                                                w,
                                                cx,
                                            );
                                        }
                                        if !r.is_empty() {
                                            s.select_text(r, w, cx)
                                        }
                                        cx.notify()
                                    }))
                            }),
                    ),
                )
            }
        } else if t.panel == Some(Panel::Filter) {
            if t.data.did_search {
                let n = t.data.hits.len();
                list = list.child(
                    h_flex()
                        .child(format!(
                            "{} 条匹配{}",
                            n,
                            if n == 2000 { "（已达上限）" } else { "" }
                        ))
                        .child(button("log-previous", "上一页").on_click(cx.listener(
                            |s, _, _, cx| {
                                if let Some(t) = &mut s.text {
                                    t.data.offset = t.data.offset.saturating_sub(100);
                                    cx.notify()
                                }
                            },
                        )))
                        .child(button("log-next", "下一页").on_click(cx.listener(
                            move |s, _, _, cx| {
                                if let Some(t) = &mut s.text
                                    && t.data.offset + 100 < n
                                {
                                    t.data.offset += 100;
                                    cx.notify()
                                }
                            },
                        ))),
                );
                for (i, hit) in t.data.hits.iter().enumerate().skip(t.data.offset).take(100) {
                    let offset = hit.offset;
                    let line = hit.line - 1;
                    list = list.child(
                        div()
                            .id(("hit", i))
                            .cursor_pointer()
                            .py_1()
                            .child(format!("{}  {}", hit.line, hit.text))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.select_result(line, Some(offset), w, cx)
                            })),
                    )
                }
            } else {
                for (i, line) in self
                    .markdown
                    .as_ref()?
                    .input
                    .read(cx)
                    .value()
                    .lines()
                    .enumerate()
                    .filter(|(_, l)| l.contains(&*q))
                    .take(200)
                {
                    list = list.child(
                        div()
                            .id(("local-line", i))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.select_result(i, None, w, cx)),
                            )
                            .py_1()
                            .child(format!(
                                "{}  {}",
                                i + 1,
                                line.chars().take(200).collect::<String>()
                            )),
                    )
                }
            }
        } else {
            return None;
        }
        Some(list.into_any_element())
    }
}
pub(super) fn workbook_copy(rows: Vec<Vec<String>>) -> kernova_sheet::Workbook {
    use kernova_sheet::{Cell, CellRef, SheetProps, Value, Workbook};
    let mut book = Workbook::builder();
    let cells: Vec<_> = rows
        .into_iter()
        .enumerate()
        .flat_map(|(i, row)| {
            row.into_iter().enumerate().map(move |(j, v)| {
                (
                    CellRef::new(i as u32, j as u32),
                    Cell::value(Value::Text(v)),
                )
            })
        })
        .collect();
    book.sheet(
        SheetProps {
            name: "数据".into(),
            ..Default::default()
        },
        cells,
    );
    book.build()
}

#[cfg(test)]
mod tests {
    use super::super::{Panel, tests::config};
    use crate::workspace::ribbon::tests::settle;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kernova_text::{MAX_EDIT, PAGE, search::Hit};
    use std::{
        fs::File,
        io::{Seek as _, SeekFrom, Write as _},
    };

    #[gpui_kit::test]
    async fn wide_grid_field_is_bound_to_the_visible_page(cx: &mut TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        let (dir, w, view) = config(cx).await;
        let path = dir.path().join("列.tsv");
        let line = (1..=31)
            .map(|n| format!("字段{n}"))
            .collect::<Vec<_>>()
            .join("\t");
        std::fs::write(&path, &line).unwrap();
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| s.open_path(path, w, cx))
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| view.update(cx, |s, cx| s.show_grid(w, cx)))
            .unwrap();
        settle(w, cx);
        for _ in 0..5 {
            cx.update_window(w, |_, w, cx| w.click("columns-next", cx))
                .unwrap();
            settle(w, cx);
        }
        cx.update_window(w, |_, w, cx| w.click(("cell", 30usize), cx))
            .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            let t = view.read(cx).text.as_ref().unwrap();
            assert_eq!(t.data.cell, Some((0, 30)));
            assert_eq!(t.value.read(cx).value(), "字段31");
            w.click("columns-prev", cx);
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let t = s.text.as_mut().unwrap();
                assert!(t.data.cell.is_none());
                t.data.query_changed("31:字段");
                assert_eq!(t.data.first_column, 30);
                s.set_cell(w, cx);
                assert_eq!(s.markdown.as_ref().unwrap().input.read(cx).value(), line);
            })
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn jumping_to_a_large_log_hit_keeps_the_other_results(cx: &mut TestAppContext) {
        let (dir, w, view) = config(cx).await;
        let path = dir.path().join("大日志.log");
        let mut file = File::create(&path).unwrap();
        file.write_all(&b"INFO synthetic record\n".repeat(PAGE as usize / 20))
            .unwrap();
        file.seek(SeekFrom::Start(MAX_EDIT + 1)).unwrap();
        file.write_all("ERROR 尾部\n".as_bytes()).unwrap();
        drop(file);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| s.open_path(path, w, cx))
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            let filter = view.read(cx).text.as_ref().unwrap().query.clone();
            filter.update(cx, |input, cx| input.set_value("ERROR", w, cx));
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let t = s.text.as_mut().unwrap();
                assert!(t.readonly());
                t.panel = Some(Panel::Filter);
                t.data.hits = vec![Hit {
                    offset: MAX_EDIT + 1,
                    line: 8000,
                    text: "ERROR 尾部".into(),
                }];
                t.data.did_search = true;
                s.select_result(7999, Some(MAX_EDIT + 1), w, cx)
            })
        })
        .unwrap();
        settle(w, cx);
        cx.read(|cx| {
            let s = view.read(cx);
            let t = s.text.as_ref().unwrap();
            assert_eq!(t.query.read(cx).value(), "ERROR");
            assert_eq!(t.data.hits.len(), 1);
            assert_eq!(t.page.unwrap().start, MAX_EDIT + 1);
            assert!(
                s.markdown
                    .as_ref()
                    .unwrap()
                    .input
                    .read(cx)
                    .value()
                    .contains("尾部")
            );
            assert!(!s.modified(cx));
        });
    }
}
