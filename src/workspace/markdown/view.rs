//! A continuous writing surface. Width goes to the text first, then
//! to a live preview and, when there's room, a persistent outline.
use super::*;
use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        h_flex,
        input::Editor as SourceEditor,
        text::{MarkdownExtensions, TextView, TextViewStyle},
        v_flex,
    },
    prelude::FluentBuilder as _,
};
use neo_ui::{
    Button, CopyButton, DropdownMenu as _, MenuItem, Segmented, SmoothUniformListExt as _,
};
use std::sync::LazyLock;

actions!(
    markdown,
    [
        Library,
        Strong,
        Emphasis,
        Hyperlink,
        InlineCode,
        CodeBlock,
        ShowSource,
        ShowSplit,
        ShowPreview,
        ShowWriter,
        EditSourceHere,
        ForwardTab,
        BackwardTab,
        Search,
        UndoPreview,
        RedoPreview,
        Replace
    ]
);

pub(super) fn bind_keys(cx: &mut App) {
    let key = |mac, other| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let here = Some("MarkdownView");
    let reading = Some("MarkdownReading || MarkdownWriting");
    cx.bind_keys([
        KeyBinding::new("tab", ForwardTab, Some("MarkdownWriting")),
        KeyBinding::new("shift-tab", BackwardTab, Some("MarkdownWriting")),
        KeyBinding::new(key("cmd-shift-f", "ctrl-shift-f"), Library, here),
        KeyBinding::new(key("cmd-b", "ctrl-b"), Strong, here),
        KeyBinding::new(key("cmd-i", "ctrl-i"), Emphasis, here),
        KeyBinding::new(key("cmd-k", "ctrl-k"), Hyperlink, here),
        KeyBinding::new(key("cmd-e", "ctrl-e"), InlineCode, here),
        KeyBinding::new(key("cmd-shift-k", "ctrl-shift-k"), CodeBlock, here),
        KeyBinding::new(key("cmd-1", "ctrl-1"), ShowSource, here),
        KeyBinding::new(key("cmd-2", "ctrl-2"), ShowSplit, here),
        KeyBinding::new(key("cmd-3", "ctrl-3"), ShowPreview, here),
        KeyBinding::new(key("cmd-4", "ctrl-4"), ShowWriter, here),
        KeyBinding::new(key("cmd-shift-e", "ctrl-shift-e"), EditSourceHere, here),
        KeyBinding::new(key("cmd-f", "ctrl-f"), Search, here),
        KeyBinding::new(key("cmd-alt-f", "ctrl-h"), Replace, here),
        KeyBinding::new(key("cmd-z", "ctrl-z"), UndoPreview, reading),
        KeyBinding::new(key("cmd-shift-z", "ctrl-y"), RedoPreview, reading),
    ]);
}

static EXTENSIONS: LazyLock<MarkdownExtensions> = LazyLock::new(visual::extensions);

const TOOLS: &[(&str, IconName, &str, Mark)] = &[
    ("md-bold", IconName::Bold, "粗体", Mark::Bold),
    ("md-italic", IconName::Italic, "斜体", Mark::Italic),
    ("md-link", IconName::Link, "插入链接", Mark::Link),
    ("md-task", IconName::ListChecks, "任务列表", Mark::Task),
    ("md-code", IconName::Code, "行内代码", Mark::Inline),
    ("md-block", IconName::CodeXml, "代码块", Mark::Fence),
    ("md-quote", IconName::Quote, "引用", Mark::Quote),
    ("md-list", IconName::List, "无序列表", Mark::List),
    (
        "md-ordered",
        IconName::ListOrdered,
        "有序列表",
        Mark::Ordered,
    ),
    ("md-strike", IconName::Strikethrough, "删除线", Mark::Strike),
    ("md-table", IconName::Table, "插入表格", Mark::Table),
    ("md-picture", IconName::Image, "插入图片", Mark::Picture),
    (
        "md-rule",
        IconName::SeparatorHorizontal,
        "分隔线",
        Mark::Rule,
    ),
];

fn tool(id: &'static str, icon: IconName, tooltip: &'static str) -> Button {
    Button::new(id)
        .compact()
        .ghost()
        .icon(icon)
        .accessibility_label(tooltip)
        .tooltip(tooltip)
}

fn command(
    label: impl Into<SharedString>,
    workspace: &WeakEntity<Workspace>,
    run: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> MenuItem {
    let workspace = workspace.clone();
    MenuItem::new(label).on_click(move |_, w, cx| {
        let _ = workspace.update(cx, |this, cx| run(this, w, cx));
    })
}

impl Workspace {
    fn toolbar(
        &self,
        md: &Markdown,
        mode: Mode,
        outline: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = w.viewport_size().width;
        let rem = w.rem_size();
        let split = self.split_fits(w, cx);
        let short = width < rem * 42.;
        let fixed = if short {
            22.
        } else if split {
            31.
        } else {
            27.
        };
        let slots = (((width / rem) - fixed) / 2.1).clamp(0., TOOLS.len() as f32) as usize;
        let weak = cx.weak_entity();
        let headings = weak.clone();
        let wrap = md.wrap;
        let e = md.input.read(cx);
        let in_table = e
            .text()
            .slice_line(e.cursor_position().line as usize)
            .chars()
            .take(4096)
            .any(|c| c == '|');
        let border = cx.theme().border;
        let mut bar = h_flex()
            .h(rems(2.9))
            .flex_none()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(border)
            .child(
                Button::new("md-file")
                    .ghost()
                    .compact()
                    .label("文件")
                    .on_click(
                        cx.listener(|this, _, w, cx| this.open_document(&OpenDocument, w, cx)),
                    ),
            )
            .child(
                tool("md-outline", IconName::PanelLeft, "切换大纲")
                    .selected(outline)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(md) = &mut this.markdown {
                            md.outline = Some(!outline);
                            crate::state::update(cx, |s| s.markdown_outline = md.outline);
                            md.focus(w, cx);
                            cx.notify();
                        }
                    })),
            );
        if mode != Mode::Preview {
            bar = bar.child(div().w_px().h_4().mx_1().bg(border)).child(
                tool("md-heading", IconName::Heading, "标题级别").dropdown_menu(
                    move |mut menu, _, _| {
                        for i in 1..=6 {
                            menu = menu.item(command(
                                format!("{} 级标题", i),
                                &headings,
                                move |this, w, cx| this.mark(Mark::Heading(i), w, cx),
                            ));
                        }
                        menu
                    },
                ),
            );
            for &(id, icon, title, mark) in &TOOLS[..slots] {
                if matches!(mark, Mark::Task | Mark::Table) {
                    bar = bar.child(div().w_px().h_4().mx_1().bg(border));
                }
                bar = bar.child(
                    tool(id, icon, title)
                        .on_click(cx.listener(move |this, _, w, cx| this.mark(mark, w, cx))),
                );
            }
        }
        let extra =
            tool("md-more", IconName::Ellipsis, "更多操作").dropdown_menu(move |mut menu, w, _| {
                if mode != Mode::Preview {
                    for &(_, icon, label, mark) in &TOOLS[slots..] {
                        menu = menu.item(
                            command(label, &weak, move |this, w, cx| this.mark(mark, w, cx))
                                .icon(icon),
                        );
                    }
                    if slots < TOOLS.len() {
                        menu = menu.separator();
                    }
                    menu = menu
                        .item(command("插入或替换图片…", &weak, |this, w, cx| {
                            this.choose_picture(&super::super::InsertPicture, w, cx)
                        }))
                        .item(command(
                            "编辑此处源码  Ctrl+Shift+E",
                            &weak,
                            |this, w, cx| this.fragment(None, w, cx),
                        ))
                        .item(command(
                            "编辑图片说明与路径",
                            &weak,
                            |this, w, cx| this.link_form(true, w, cx),
                        ));
                    if in_table {
                        for &(op, label) in table::COMMANDS {
                            menu = menu.item(command(label, &weak, move |this, w, cx| {
                                if let Some(md) = &this.markdown {
                                    md.table_op(op, w, cx);
                                }
                            }));
                        }
                        menu = menu.separator();
                    }
                    menu = menu.item(
                        command("自动换行", &weak, |this, w, cx| {
                            if let Some(md) = &mut this.markdown {
                                md.wrap = !md.wrap;
                                md.input.update(cx, |e, cx| e.set_soft_wrap(md.wrap, w, cx));
                                md.focus(w, cx);
                                cx.notify();
                            }
                        })
                        .checked(wrap),
                    );
                }
                menu.item(command("回到光标", &weak, |this, w, cx| {
                    if let Some(md) = &mut this.markdown {
                        md.paused = false;
                        md.focus(w, cx);
                        let e = md.input.read(cx);
                        let (selection, reversed, cursor) =
                            (e.selected_range(), e.is_selection_reversed(), e.cursor());
                        md.input.update(cx, |e, cx| {
                            e.set_selected_range_with_direction(selection, reversed, cx)
                        });
                        md.reveal(cursor, cx);
                    }
                }))
                .item(command("复制为 Markdown", &weak, |this, _, cx| {
                    if let Some(md) = &this.markdown {
                        md.copy_selected(true, cx);
                    }
                }))
                .item(command("查找和替换源码", &weak, |this, w, cx| {
                    this.search_source(true, w, cx)
                }))
                .separator()
                .item(command(
                    "在文档窗口编辑副本",
                    &weak,
                    |this, _, cx| this.document_copy(cx),
                ))
                .item(command(
                    "笔记库、查找与替换…",
                    &weak,
                    |s, w, cx| s.choose_project(w, cx),
                ))
                .item(command("文件属性与围栏诊断", &weak, |s, w, cx| {
                    s.note_regions(w, cx)
                }))
                .item(command(
                    "专注写作（按 Esc 退出）",
                    &weak,
                    |s, w, cx| {
                        s.change_mode(Mode::Write, w, cx);
                        if let Some(md) = &mut s.markdown {
                            md.focus_mode = true;
                            cx.notify()
                        }
                    },
                ))
                .item(command("插入目录", &weak, |s, w, cx| {
                    s.insert_note_toc(w, cx)
                }))
                .item(command("导出演示文稿副本…", &weak, |s, w, cx| {
                    s.export_deck(w, cx)
                }))
                .item(command("导出 DOCX 副本…", &weak, |s, w, cx| {
                    s.project_markdown(cx);
                    let doc = s.editor.read(cx).document().clone();
                    s.export_copy(
                        "文档副本.docx",
                        move |path| {
                            kernova_format::save(path, kernova_format::Format::Docx, &doc)?;
                            Ok(())
                        },
                        w,
                        cx,
                    )
                }))
                .item(command("导出 PDF…", &weak, |this, w, cx| {
                    this.export_pdf(&super::super::ExportPdf, w, cx)
                }))
                .max_h((w.viewport_size().height - px(110.)).max(px(140.)))
                .scrollable(true)
            });
        let mut modes = Segmented::new("md-mode").small().trough();
        let mut choices = Vec::new();
        for (value, label, icon, hint) in [
            (
                Mode::Source,
                "源码",
                IconName::FileCode,
                "只显示源码 (Ctrl+1)",
            ),
            (
                Mode::Split,
                "分栏",
                IconName::Columns2,
                "并排编辑与预览 (Ctrl+2)",
            ),
            (Mode::Preview, "预览", IconName::Eye, "只显示预览 (Ctrl+3)"),
            (
                Mode::Write,
                "写作",
                IconName::PenLine,
                "直接编辑排版后的正文 (Ctrl+4)",
            ),
        ] {
            if value == Mode::Split && !split {
                continue;
            }
            modes = if short {
                modes.child(label)
            } else {
                modes.child_with(gpui_kit::component::Icon::new(icon).size_4(), label)
            };
            modes = modes.description(hint);
            if value == mode {
                modes = modes.selected_index(choices.len());
            }
            choices.push(value);
        }
        let modes =
            modes.on_click(cx.listener(move |this, index: &usize, w, cx| {
                this.change_mode(choices[*index], w, cx)
            }));
        bar.child(extra).child(div().flex_1()).child(modes)
    }

    fn document_copy(&mut self, cx: &mut Context<Self>) {
        self.project_markdown(cx);
        let doc = self.editor.read(cx).document().clone();
        let task = super::super::open_window(cx);
        cx.spawn(async move |_, cx| {
            let (handle, workspace) = task.await?;
            handle.update(cx, |_, w, cx| {
                workspace.update(cx, |this, cx| this.apply_template(doc, w, cx))
            })
        })
        .detach_and_log_err(cx);
    }

    pub(in crate::workspace) fn jump_to(
        &mut self,
        offset: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if md.revision != md.indexed {
            return;
        }
        md.input
            .update(cx, |e, cx| e.set_selected_range(offset..offset, cx));
        if md.writing(w) {
            md.ensure_body(cx);
        }
        md.focus(w, cx);
        md.reveal(offset, cx);
        if w.viewport_size().width < px(1000.) {
            md.outline = Some(false);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn markdown_link(
        &mut self,
        url: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(hash) = url.strip_prefix('#') {
            let target = kernova_format::percent_decode(hash).to_lowercase();
            if let Some(offset) = self
                .markdown
                .as_ref()
                .and_then(|md| md.index.headings.iter().find(|h| h.anchor == target))
                .map(|h| h.offset)
            {
                self.jump_to(offset, w, cx);
            } else {
                self.notify(neo_ui::Toast::warning("未找到对应的标题。"), w, cx);
            }
            return;
        }
        // Resolve local links only on click. Open in a separate editor so
        // unsaved work and the reading position in this note stay intact.
        if let Some(folder) = self.file.as_ref().and_then(|file| file.path.parent())
            && let Some(path) = kernova_format::local_markdown_file(folder, url)
            && kernova_format::Format::from_path(&path) == Some(kernova_format::Format::Markdown)
        {
            let anchor = url
                .split_once('#')
                .map(|(_, s)| kernova_format::percent_decode(s).to_lowercase());
            let task = super::super::open_window(cx);
            cx.spawn(async move |_, cx| {
                let (handle, workspace) = task.await?;
                handle.update(cx, |_, w, cx| {
                    workspace.update(cx, |this, cx| this.load_at(path, anchor, w, cx))
                })
            })
            .detach_and_log_err(cx);
            return;
        }
        if !url.chars().any(char::is_control)
            && ["https://", "http://", "mailto:"]
                .iter()
                .any(|prefix| url.starts_with(prefix))
        {
            let prompt = w.prompt(
                PromptLevel::Info,
                "打开外部链接？",
                Some(url),
                &["打开", "取消"],
                cx,
            );
            let url = url.to_owned();
            cx.spawn(async move |_, cx| {
                if matches!(prompt.await, Ok(0)) {
                    cx.update(|cx| cx.open_url(&url));
                }
            })
            .detach();
        } else {
            self.notify(
                neo_ui::Toast::warning(
                    "无法打开链接。可使用本地 Markdown 文件、标题锚点、网页或邮件地址。",
                ),
                w,
                cx,
            );
        }
    }

    fn outline(&self, md: &Markdown, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, subtle, border, accent, fg) = (
            theme.muted,
            theme.muted_foreground,
            theme.border,
            theme.primary,
            theme.foreground,
        );
        let headings = &md.index.headings;
        let cursor = md.input.read(cx).cursor();
        let active = headings
            .partition_point(|h| h.offset <= cursor)
            .checked_sub(1);
        // Move only on chapter changes so manual scrolling remains possible.
        if md.active_heading.replace(active) != active
            && let Some(i) = active
        {
            md.outline_scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        let rows = if headings.is_empty() {
            div()
                .p_2()
                .text_sm()
                .text_color(subtle)
                .child("添加标题后即可在这里跳转。")
                .into_any_element()
        } else {
            let index = md.index.clone();
            let workspace = cx.weak_entity();
            uniform_list("md-headings", headings.len(), move |range, _, _| {
                range
                    .map(|i| {
                        let h = &index.headings[i];
                        let offset = h.offset;
                        let selected = active == Some(i);
                        let text = if h.title.is_empty() {
                            "无标题".to_owned()
                        } else {
                            h.title.clone()
                        };
                        let weak = workspace.clone();
                        div()
                            .id(("md-heading-row", i))
                            .test_support()
                            .w_full()
                            .h(rems(2.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .pl(px(9. + f32::from(h.depth - 1) * 12.))
                            .pr_2()
                            .text_sm()
                            .rounded_md()
                            .text_color(if selected { accent } else { fg })
                            .when(selected, |d| {
                                d.bg(accent.opacity(0.10)).font_weight(FontWeight::SEMIBOLD)
                            })
                            .hover(move |d| d.bg(muted))
                            .child(div().min_w_0().truncate().child(text))
                            .on_click(move |_, w, cx| {
                                let _ = weak.update(cx, |this, cx| this.jump_to(offset, w, cx));
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .size_full()
            .smooth_scrollbar("md-outline-scroll", &md.outline_scroll)
            .into_any_element()
        };
        v_flex()
            .id("md-outline-pane")
            .test_support()
            .h_full()
            .flex_none()
            .w(rems(12.5))
            .border_r_1()
            .border_color(border)
            .bg(muted.opacity(0.28))
            .p_2()
            .gap_1()
            .child(
                h_flex()
                    .mx_2()
                    .h_8()
                    .gap_2()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("大纲")
                    .child(
                        div()
                            .text_xs()
                            .text_color(subtle)
                            .child(headings.len().to_string()),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(rows))
    }

    fn markdown_preview(&self, md: &Markdown, editable: bool, cx: &mut Context<Self>) -> Div {
        let images = md.images.clone();
        let tasks = cx.weak_entity();
        let links = tasks.clone();
        let code = tasks.clone();
        let location = md.location();
        let mut table = StyleRefinement::default();
        table.overflow.x = Some(Overflow::Scroll);
        let style = TextViewStyle::default()
            .table(table)
            .table_cell(StyleRefinement::default().px_3().whitespace_nowrap())
            .code_block(
                StyleRefinement::default()
                    .px_4()
                    .pt_9()
                    .pb_3()
                    .text_size(rems(0.9)),
            );
        let view = TextView::new(&md.preview)
            .markdown_extensions(EXTENSIONS.clone())
            .image_source(move |uri| {
                let name = uri.to_string();
                if let Some(path) = images.get(&name) {
                    return path.clone().into();
                }
                if name.len() < 12 * 1024 * 1024
                    && ["png", "jpeg", "gif", "webp"]
                        .iter()
                        .any(|kind| name.starts_with(&format!("data:image/{kind};base64,")))
                {
                    return uri.clone().into();
                }
                ImageSource::from(|_: &mut Window, _: &mut App| {
                    Some(Err(ImageCacheError::Asset("图片不可用".into())))
                })
            })
            .on_task_toggle(move |ev, w, cx| {
                let _ = tasks.update(cx, |this, cx| {
                    this.toggle_task(location, ev.marker_range(), ev.checked(), w, cx)
                });
            })
            .on_link_click(move |url, _, w, cx| {
                if !editable || w.modifiers().control || w.modifiers().platform {
                    let _ = links.update(cx, |this, cx| {
                        if this
                            .markdown
                            .as_ref()
                            .is_some_and(|md| md.accepts(location))
                        {
                            this.markdown_link(url, w, cx);
                        }
                    });
                }
            })
            .code_block_actions(move |block, _, cx| {
                let code = code.clone();
                let span = block.span.as_ref().map(|s| s.start..s.end);
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .when(!editable || span.is_none(), |d| {
                        d.when_some(block.lang(), |d, l| {
                            d.child(div().max_w(rems(9.)).truncate().child(l))
                        })
                    })
                    .when_some(span.filter(|_| editable), |d, at| {
                        d.child(
                            Button::new("md-fence")
                                .compact()
                                .ghost()
                                .label(block.lang().unwrap_or_else(|| "代码".into()))
                                .tooltip("选择语言或编辑代码块")
                                .dropdown_menu(move |mut menu, _, _| {
                                    let range = at.clone();
                                    menu = menu
                                        .item(command(
                                            "编辑代码块源码",
                                            &code,
                                            move |this, w, cx| {
                                                this.fenced_action(
                                                    location,
                                                    range.clone(),
                                                    None,
                                                    w,
                                                    cx,
                                                )
                                            },
                                        ))
                                        .separator();
                                    for lang in [
                                        "text",
                                        "rust",
                                        "python",
                                        "javascript",
                                        "typescript",
                                        "java",
                                        "cpp",
                                        "go",
                                        "bash",
                                        "sql",
                                        "json",
                                        "yaml",
                                        "html",
                                        "css",
                                    ] {
                                        let range = at.clone();
                                        menu =
                                            menu.item(command(lang, &code, move |this, w, cx| {
                                                this.fenced_action(
                                                    location,
                                                    range.clone(),
                                                    Some(lang),
                                                    w,
                                                    cx,
                                                )
                                            }));
                                    }
                                    menu.max_h(rems(18.)).scrollable(true)
                                }),
                        )
                    })
                    .child(
                        CopyButton::new("copy-code", block.code())
                            .tooltip("复制代码")
                            .accessibility_label("复制代码")
                            .size(rems(1.4)),
                    )
            })
            .inline_code_style(StyleRefinement::default().py_0())
            .style(style)
            .scrollable(true)
            .selectable(!editable)
            .size_full();
        h_flex()
            .h_full()
            .min_w_0()
            .flex_1()
            .justify_center()
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .id("markdown-preview-pane")
                    .key_context(if editable {
                        "MarkdownWriting"
                    } else {
                        "MarkdownReading"
                    })
                    .test_support()
                    .track_focus(&md.preview_focus)
                    .size_full()
                    .max_w(rems(54.))
                    .when(editable, |d| {
                        d.cursor_text()
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::writer_down))
                            .on_mouse_move(cx.listener(Self::writer_move))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::writer_up))
                            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::writer_up))
                            .on_key_down(cx.listener(Self::writer_key))
                    })
                    .px_5()
                    .py_4()
                    .when(md.input.read(cx).text().len() == 0, |d| {
                        d.child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .text_sm()
                                .child(if editable {
                                    "用 # 加空格写标题，或直接输入正文"
                                } else {
                                    "文档暂无内容"
                                }),
                        )
                    })
                    .when(md.input.read(cx).text().len() > 0, |d| d.child(view))
                    .child(self.writer_canvas(editable, cx))
                    .when(editable, |d| d.children(self.floating_tools(md, cx))),
            )
    }

    fn floating_tools(&self, md: &Markdown, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !md.writer.active || md.panel.is_some() || md.input.read(cx).selected_range().is_empty()
        {
            return None;
        }
        let bounds = md.writer.bounds.get();
        let caret = md
            .caret(md.input.read(cx).cursor(), cx)
            .filter(|b| bounds.contains(&b.origin))?;
        // Keep the controls clear of the active line and the selected text.
        let left = (caret.left() - bounds.left() + px(30.))
            .clamp(px(4.), (bounds.size.width - px(170.)).max(px(4.)));
        let top = if caret.top() - bounds.top() > px(45.) {
            caret.top() - bounds.top() - px(41.)
        } else {
            caret.bottom() - bounds.top() + px(6.)
        };
        let actions = [
            ("float-bold", Mark::Bold, IconName::Bold, "粗体"),
            ("float-italic", Mark::Italic, IconName::Italic, "斜体"),
            (
                "float-strike",
                Mark::Strike,
                IconName::Strikethrough,
                "删除线",
            ),
            ("float-code", Mark::Inline, IconName::Code, "行内代码"),
            ("float-link", Mark::Link, IconName::Link, "编辑链接"),
        ];
        Some(
            h_flex()
                .id("md-floating")
                .absolute()
                .occlude()
                .left(left)
                .top(top)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .rounded_lg()
                .shadow_md()
                .p_1()
                .gap_1()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(actions.into_iter().map(|(id, mark, icon, label)| {
                    tool(id, icon, label)
                        .on_click(cx.listener(move |this, _, w, cx| this.mark(mark, w, cx)))
                })),
        )
    }

    fn markdown_status(&self, md: &Markdown, mode: Mode, w: &Window, cx: &App) -> Div {
        let position = md.input.read(cx).cursor_position();
        let t = cx.theme();
        let wide = w.viewport_size().width >= rems(43.).to_pixels(w.rem_size());
        h_flex()
            .flex_none()
            .border_t_1()
            .border_color(t.border)
            .px_3()
            .h(rems(1.8))
            .gap_3()
            .text_xs()
            .text_color(t.muted_foreground)
            .child(div().text_color(t.primary).child("Markdown"))
            .when(mode != Mode::Preview, |d| {
                d.child(format!(
                    "行 {}，列 {}",
                    position.line + 1,
                    position.character + 1
                ))
            })
            .child(div().flex_1())
            .when(md.index.tasks > 0, |d| {
                d.child(format!("任务 {}/{}", md.index.checked, md.index.tasks))
            })
            .when(wide, |d| d.child(format!("{} 行", md.index.lines)))
            .child(format!("{} 字符", md.index.characters))
            .when(wide, |d| {
                d.child(if md.saved.bom { "UTF-8 BOM" } else { "UTF-8" })
                    .child(md.saved.line_ending())
            })
    }

    fn end_split_drag(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown
            && md.dragging
        {
            md.dragging = false;
            crate::state::update(cx, |s| s.markdown_split = Some(md.ratio));
            cx.notify();
        }
    }

    fn split_fits(&self, w: &Window, cx: &App) -> bool {
        let width = w.viewport_size().width;
        width >= px(800.)
            && (width < px(820.) || !self.desk.read(cx).comparing(cx) || width >= px(1600.))
    }

    pub(in crate::workspace) fn markdown_view(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let md = self.markdown.as_mut().unwrap();
        if let Some(undo) = md.pending_history.take() {
            let handle = md.input.focus_handle(cx);
            w.defer(cx, move |w, cx| {
                if undo {
                    handle.dispatch_action(&input::Undo, w, cx);
                } else {
                    handle.dispatch_action(&input::Redo, w, cx);
                }
            });
        }
        let compact = !self.split_fits(w, cx);
        let side = self.desk.read(cx).comparing(cx) && w.viewport_size().width >= px(820.);
        let width = w.viewport_size().width / if side { 2. } else { 1. };
        let md = self.markdown.as_mut().unwrap();
        md.compact = compact;
        let mode = md.mode(w);
        md.submit(mode, w, cx);
        let md = self.markdown.as_ref().unwrap();
        let outline = !md.focus_mode
            && md
                .outline
                .unwrap_or(width >= px(1190.) && !md.index.headings.is_empty());
        let split = mode == Mode::Split;
        let drawer = outline && width < px(if split { 1000. } else { 740. });
        let margin = if outline && !drawer {
            w.rem_size() * 12.5
        } else {
            px(0.)
        };
        let available = (width - margin - px(5.)).max(px(1.));
        let left = (available * (f32::from(md.ratio) / 1000.)).clamp(
            px(320.).min(available / 2.),
            (available - px(320.)).max(available / 2.),
        );
        let trace = cx.weak_entity();
        let input_id = md.input.entity_id();
        let content = h_flex()
            .relative()
            .size_full()
            .min_h_0()
            .items_stretch()
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if let Some(md) = &mut this.markdown
                    && md.dragging
                {
                    md.ratio =
                        (((ev.position.x - margin) / available) * 1000.).clamp(200., 800.) as u16;
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_split_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_split_drag))
            .when(outline && !drawer, |d| d.child(self.outline(md, cx)))
            .when(matches!(mode, Mode::Source | Mode::Split), |d| {
                d.child(
                    div()
                        .id("markdown-source-pane")
                        .test_support()
                        .min_w_0()
                        .when(split, |d| d.w(left).flex_none())
                        .when(!split, |d| d.flex_1())
                        .h_full()
                        .overflow_hidden()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(md) = &mut this.markdown {
                                    md.writer.deactivate();
                                    md.paused = false;
                                    cx.notify();
                                }
                            }),
                        )
                        .pt_2()
                        .child(
                            SourceEditor::new(&md.input)
                                .aria_label("Markdown 源码")
                                .appearance(false)
                                .bordered(false)
                                .size_full()
                                .text_size(rems(0.95)),
                        )
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, _, cx| {
                                    if let Some(entity) = trace.upgrade()
                                        && let Some(md) = &entity.read(cx).markdown
                                        && md.input.entity_id() == input_id
                                    {
                                        md.frame.source_paint(md.revision);
                                    }
                                },
                            )
                            .absolute()
                            .size_0(),
                        ),
                )
            })
            // GPUI dispatches history to the previously painted focus node.
            // Keep the single buffer mounted with a one-row viewport so
            // Ctrl+Z/Y work in writing mode without switching focus.
            .when(mode == Mode::Write, |d| {
                d.child(
                    div()
                        .absolute()
                        .w(px(1.))
                        .h(px(1.))
                        .overflow_hidden()
                        .opacity(0.)
                        .child(
                            div()
                                .w(rems(42.))
                                .h_8()
                                .child(SourceEditor::new(&md.input).size_full()),
                        ),
                )
            })
            .when(split, |d| {
                d.child(
                    div()
                        .id("md-divider")
                        .test_support()
                        .cursor_col_resize()
                        .h_full()
                        .w(px(5.))
                        .flex_none()
                        .px(px(2.))
                        .child(div().h_full().w_px().bg(cx.theme().border))
                        .hover(|d| d.bg(cx.theme().primary.opacity(0.15)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(md) = &mut this.markdown {
                                    md.dragging = true;
                                    cx.notify();
                                }
                            }),
                        ),
                )
            })
            .when_some(md.frame.primer(), |d, view| {
                d.child(
                    div()
                        .absolute()
                        .size(px(1.))
                        .overflow_hidden()
                        .opacity(0.)
                        .child(TextView::new(view).markdown_extensions(EXTENSIONS.clone())),
                )
            })
            .when(mode != Mode::Source, |d| {
                d.child(self.markdown_preview(md, mode != Mode::Preview, cx))
            })
            .when(drawer, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .occlude()
                        .bg(cx.theme().background)
                        .shadow_md()
                        .child(self.outline(md, cx)),
                )
            });
        let body = self.desk.read(cx).beside(content.into_any_element(), w, cx);
        v_flex()
            .id("markdown-workspace")
            .test_support()
            .key_context("MarkdownView")
            .w_full()
            .flex_1()
            .min_h_0()
            .capture_action(cx.listener(Self::enter))
            .capture_action(cx.listener(|this, _: &input::Indent, w, cx| {
                if let Some(md) = &this.markdown
                    && md.input.focus_handle(cx).is_focused(w)
                    && md.table_op(table::Op::Next, w, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Outdent, w, cx| {
                if let Some(md) = &this.markdown
                    && md.input.focus_handle(cx).is_focused(w)
                    && md.table_op(table::Op::Previous, w, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Paste, w, cx| {
                if this
                    .markdown
                    .as_ref()
                    .is_some_and(|md| md.input.focus_handle(cx).is_focused(w))
                    && this.paste_picture(w, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(|this, _: &UndoPreview, w, cx| this.markdown_history(true, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &RedoPreview, w, cx| this.markdown_history(false, w, cx)),
            )
            .on_action(cx.listener(|this, _: &Strong, w, cx| this.mark(Mark::Bold, w, cx)))
            .on_action(cx.listener(|this, _: &Emphasis, w, cx| this.mark(Mark::Italic, w, cx)))
            .on_action(cx.listener(|this, _: &Hyperlink, w, cx| this.mark(Mark::Link, w, cx)))
            .on_action(cx.listener(|this, _: &InlineCode, w, cx| this.mark(Mark::Inline, w, cx)))
            .on_action(cx.listener(|this, _: &CodeBlock, w, cx| this.mark(Mark::Fence, w, cx)))
            .on_action(
                cx.listener(|this, _: &ShowSource, w, cx| this.change_mode(Mode::Source, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowSplit, w, cx| this.change_mode(Mode::Split, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowPreview, w, cx| this.change_mode(Mode::Preview, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowWriter, w, cx| this.change_mode(Mode::Write, w, cx)),
            )
            .on_action(cx.listener(|this, _: &ForwardTab, w, cx| this.writer_tab(false, w, cx)))
            .on_action(cx.listener(|this, _: &BackwardTab, w, cx| this.writer_tab(true, w, cx)))
            .on_action(cx.listener(|this, _: &EditSourceHere, w, cx| this.fragment(None, w, cx)))
            .on_action(cx.listener(|this, _: &Library, w, cx| this.choose_project(w, cx)))
            .on_action(cx.listener(|this, _: &Search, w, cx| this.find_text(false, w, cx)))
            .on_action(cx.listener(|this, _: &Replace, w, cx| this.find_text(true, w, cx)))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| {
                if ev.keystroke.key == "escape"
                    && let Some(md) = &mut this.markdown
                    && md.focus_mode
                {
                    md.focus_mode = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape"
                    && this.markdown.as_ref().is_some_and(|md| md.panel.is_some())
                {
                    this.dismiss_panel(w, cx);
                    cx.stop_propagation();
                }
            }))
            .when(!md.focus_mode, |d| {
                d.child(self.toolbar(md, mode, outline, w, cx))
            })
            .children(self.project_bar(cx))
            .when_some(md.panel.as_ref(), |d, p| d.child(self.panel_bar(p, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body),
            )
            .child(self.markdown_status(md, mode, w, cx))
            .into_any_element()
    }
}
