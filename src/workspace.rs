//! The main window: toolbar, the paginated editor and a status bar, with
//! opening and saving files, and answering MCP agents.

mod agent_dialog;
mod mcp;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Alignment, Document, ListKind, Origin, StyleId};
use kernova_editor::actions as editor_actions;
use kernova_editor::{Editor, EditorEvent};
use kernova_format::Format;
use mcp::McpLink;
use std::path::{Path, PathBuf};

actions!(
    kernova,
    [
        NewDocument,
        OpenDocument,
        SaveDocument,
        SaveDocumentAs,
        ConnectAgents
    ]
);

const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    cx.bind_keys([
        KeyBinding::new(key("cmd-n", "ctrl-n"), NewDocument, Some(CONTEXT)),
        KeyBinding::new(key("cmd-o", "ctrl-o"), OpenDocument, Some(CONTEXT)),
        KeyBinding::new(key("cmd-s", "ctrl-s"), SaveDocument, Some(CONTEXT)),
        KeyBinding::new(
            key("cmd-shift-s", "ctrl-shift-s"),
            SaveDocumentAs,
            Some(CONTEXT),
        ),
    ]);
}

/// The file a document came from or was saved to.
#[derive(Clone, Debug)]
struct FileInfo {
    path: PathBuf,
    format: Format,
}

/// What to do once unsaved changes are dealt with.
enum AfterSave {
    NewDocument,
    Open(Option<PathBuf>),
    Close,
}

pub struct Workspace {
    editor: Entity<Editor>,
    file: Option<FileInfo>,
    /// Set once the user agreed to close, so the next close goes through.
    closing: bool,
    busy: bool,
    mcp: McpLink,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| Editor::new(Document::new(), cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if *event == EditorEvent::Edited {
                this.update_title(window, cx);
            }
            cx.notify();
        });
        let workspace = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            workspace
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        window.focus(&editor.focus_handle(cx), cx);
        let mut this = Workspace {
            editor,
            file: None,
            closing: false,
            busy: false,
            mcp: McpLink::new(),
            _subscriptions: vec![subscription],
        };
        this.update_title(window, cx);
        this.start_mcp(window, cx);
        this
    }

    /// The name of the document's file, if it has one.
    fn file_name(&self) -> Option<String> {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
    }

    fn display_name(&self) -> String {
        self.file_name().unwrap_or_else(|| "未命名文档".to_owned())
    }

    fn update_title(&self, window: &mut Window, cx: &App) {
        let modified = if self.editor.read(cx).is_modified() {
            "*"
        } else {
            ""
        };
        window.set_window_title(&format!("{}{} - Kernova", self.display_name(), modified));
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.editor.focus_handle(cx), cx);
    }

    fn notify(&self, notification: Notification, window: &mut Window, cx: &mut App) {
        window.push_notification(notification, cx);
    }

    // ----- Closing and unsaved changes -------------------------------------

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing || !self.editor.read(cx).is_modified() {
            return true;
        }
        self.confirm_discard(AfterSave::Close, window, cx);
        false
    }

    /// Asks whether to save unsaved changes, then carries on with `next`.
    fn confirm_discard(&mut self, next: AfterSave, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.read(cx).is_modified() {
            self.carry_on(next, window, cx);
            return;
        }
        let message = format!("是否保存对“{}”的更改？", self.display_name());
        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            Some("如果不保存，所做的更改将会丢失。"),
            &["保存", "不保存", "取消"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| match answer {
                0 => this.save(Some(next), window, cx),
                1 => this.carry_on(next, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn carry_on(&mut self, next: AfterSave, window: &mut Window, cx: &mut Context<Self>) {
        match next {
            AfterSave::NewDocument => {
                self.file = None;
                self.mcp.document_replaced();
                self.editor
                    .update(cx, |editor, cx| editor.set_document(Document::new(), cx));
                self.update_title(window, cx);
                self.focus_editor(window, cx);
            }
            AfterSave::Open(Some(path)) => self.load(path, window, cx),
            AfterSave::Open(None) => self.choose_file_to_open(window, cx),
            AfterSave::Close => {
                self.closing = true;
                window.remove_window();
            }
        }
    }

    // ----- Opening ---------------------------------------------------------

    fn new_document(&mut self, _: &NewDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(AfterSave::NewDocument, window, cx);
    }

    fn open_document(&mut self, _: &OpenDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(AfterSave::Open(None), window, cx);
    }

    /// Opens a file, asking first about unsaved changes.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(AfterSave::Open(Some(path)), window, cx);
    }

    fn choose_file_to_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("打开".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.load(path, window, cx));
        })
        .detach();
    }

    fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = path.clone();
            async move { kernova_format::open(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok((format, imported)) => {
                        this.file = Some(FileInfo { path, format });
                        this.mcp.document_replaced();
                        this.editor
                            .update(cx, |editor, cx| editor.set_document(imported.document, cx));
                        this.update_title(window, cx);
                        this.focus_editor(window, cx);
                        if !imported.warnings.is_empty() {
                            let message = imported.warnings.join("\n");
                            this.notify(
                                Notification::warning(message).title("部分内容未能完整导入"),
                                window,
                                cx,
                            );
                        }
                    }
                    Err(error) => this.notify(
                        Notification::error(error.to_string()).title("无法打开文件"),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- Saving ----------------------------------------------------------

    fn save_document(&mut self, _: &SaveDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.save(None, window, cx);
    }

    fn save_document_as(
        &mut self,
        _: &SaveDocumentAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_save_path(None, window, cx);
    }

    /// Saves to the current file, or asks for one, then carries on.
    fn save(&mut self, next: Option<AfterSave>, window: &mut Window, cx: &mut Context<Self>) {
        match self.file.clone() {
            Some(file) => self.write(file, next, window, cx),
            None => self.choose_save_path(next, window, cx),
        }
    }

    fn choose_save_path(
        &mut self,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (directory, name) = match &self.file {
            Some(file) => (
                file.path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(default_directory),
                file.path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "未命名文档.kn".to_owned()),
            ),
            None => (default_directory(), "未命名文档.kn".to_owned()),
        };
        let path = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut path))) = path.await else {
                return;
            };
            let format = Format::from_path(&path).unwrap_or_else(|| {
                path.set_extension(Format::Native.extension());
                Format::Native
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.write(FileInfo { path, format }, next, window, cx)
            });
        })
        .detach();
    }

    fn write(
        &mut self,
        file: FileInfo,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = self.editor.read(cx).document().clone();
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = file.path.clone();
            async move { kernova_format::save(&path, file.format, &doc) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        let lossy = !file.format.is_lossless();
                        let format = file.format;
                        this.file = Some(file);
                        this.editor.update(cx, |editor, cx| editor.mark_saved(cx));
                        this.update_title(window, cx);
                        if lossy {
                            this.notify(
                                Notification::info(format!(
                                    "已保存为“{}”格式。该格式无法保留 Kernova 文档的全部格式，如需完整保留，请另存为 .kn 文件。",
                                    format_label(format)
                                )),
                                window,
                                cx,
                            );
                        }
                        if let Some(next) = next {
                            this.carry_on(next, window, cx);
                        }
                    }
                    Err(error) => this.notify(
                        Notification::error(error.to_string()).title("保存失败"),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = paths.paths().first() {
            self.open_path(path.clone(), window, cx);
        }
    }

    // ----- Rendering -------------------------------------------------------

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let formatting = editor.formatting();
        let can_undo = editor.can_undo();
        let can_redo = editor.can_redo();
        let undo_tooltip = if editor.undo_origin() == Some(Origin::Mcp) {
            "撤销 MCP 所做的修改 (Ctrl+Z)"
        } else {
            "撤销 (Ctrl+Z)"
        };
        let zoom = editor.zoom();
        let style = formatting.style.clone();

        let separator = |cx: &App| div().w(px(1.)).h(px(18.)).mx_1().bg(cx.theme().border);

        h_flex()
            .px_2()
            .py_1()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                Button::new("new")
                    .ghost()
                    .small()
                    .label("新建")
                    .tooltip("新建 (Ctrl+N)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.new_document(&NewDocument, window, cx)
                    })),
            )
            .child(
                Button::new("open")
                    .ghost()
                    .small()
                    .label("打开")
                    .tooltip("打开 (Ctrl+O)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_document(&OpenDocument, window, cx)
                    })),
            )
            .child(
                Button::new("save")
                    .ghost()
                    .small()
                    .label("保存")
                    .tooltip("保存 (Ctrl+S)")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_document(&SaveDocument, window, cx)
                    })),
            )
            .child(
                Button::new("save-as")
                    .ghost()
                    .small()
                    .label("另存为")
                    .tooltip("另存为 (Ctrl+Shift+S)")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_document_as(&SaveDocumentAs, window, cx)
                    })),
            )
            .child(separator(cx))
            .child(
                Button::new("undo")
                    .ghost()
                    .small()
                    .label("撤销")
                    .tooltip(undo_tooltip)
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor
                            .update(cx, |editor, cx| editor.undo_action(window, cx));
                        this.focus_editor(window, cx);
                    })),
            )
            .child(
                Button::new("redo")
                    .ghost()
                    .small()
                    .label("重做")
                    .tooltip("重做 (Ctrl+Y)")
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor
                            .update(cx, |editor, cx| editor.redo_action(window, cx));
                        this.focus_editor(window, cx);
                    })),
            )
            .child(separator(cx))
            .children(
                [
                    (StyleId::NORMAL, "正文", "正文 (Ctrl+Shift+N)"),
                    (StyleId::heading(1), "标题 1", "标题 1 (Ctrl+Alt+1)"),
                    (StyleId::heading(2), "标题 2", "标题 2 (Ctrl+Alt+2)"),
                    (StyleId::heading(3), "标题 3", "标题 3 (Ctrl+Alt+3)"),
                ]
                .into_iter()
                .map(|(id, label, tooltip)| {
                    let selected = style == id;
                    Button::new(SharedString::from(format!("style-{id}")))
                        .ghost()
                        .small()
                        .label(label)
                        .tooltip(tooltip)
                        .selected(selected)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let id = id.clone();
                            this.editor
                                .update(cx, |editor, cx| editor.apply_style(id, window, cx));
                            this.focus_editor(window, cx);
                        }))
                }),
            )
            .child(separator(cx))
            .child(self.format_button(
                "bold",
                "B",
                "加粗 (Ctrl+B)",
                formatting.bold,
                cx,
                |editor, window, cx| editor.toggle_bold(&editor_actions::ToggleBold, window, cx),
            ))
            .child(self.format_button(
                "italic",
                "I",
                "倾斜 (Ctrl+I)",
                formatting.italic,
                cx,
                |editor, window, cx| {
                    editor.toggle_italic(&editor_actions::ToggleItalic, window, cx)
                },
            ))
            .child(self.format_button(
                "underline",
                "U",
                "下划线 (Ctrl+U)",
                formatting.underline,
                cx,
                |editor, window, cx| {
                    editor.toggle_underline(&editor_actions::ToggleUnderline, window, cx)
                },
            ))
            .child(self.format_button(
                "strike",
                "S",
                "删除线 (Ctrl+Shift+X)",
                formatting.strikethrough,
                cx,
                |editor, window, cx| {
                    editor.toggle_strikethrough(&editor_actions::ToggleStrikethrough, window, cx)
                },
            ))
            .child(separator(cx))
            .child(self.format_button(
                "bullets",
                "• 列表",
                "项目符号 (Ctrl+Shift+L)",
                formatting.list == Some(ListKind::Bullet),
                cx,
                |editor, window, cx| {
                    editor.toggle_bullet_list(&editor_actions::ToggleBulletList, window, cx)
                },
            ))
            .child(self.format_button(
                "numbers",
                "1. 列表",
                "编号",
                formatting.list == Some(ListKind::Ordered),
                cx,
                |editor, window, cx| {
                    editor.toggle_numbered_list(&editor_actions::ToggleNumberedList, window, cx)
                },
            ))
            .child(separator(cx))
            .child(self.format_button(
                "align-left",
                "左",
                "左对齐 (Ctrl+L)",
                formatting.alignment == Alignment::Left,
                cx,
                |editor, window, cx| editor.align_left(&editor_actions::AlignLeft, window, cx),
            ))
            .child(self.format_button(
                "align-center",
                "中",
                "居中 (Ctrl+E)",
                formatting.alignment == Alignment::Center,
                cx,
                |editor, window, cx| editor.align_center(&editor_actions::AlignCenter, window, cx),
            ))
            .child(self.format_button(
                "align-right",
                "右",
                "右对齐 (Ctrl+R)",
                formatting.alignment == Alignment::Right,
                cx,
                |editor, window, cx| editor.align_right(&editor_actions::AlignRight, window, cx),
            ))
            .child(self.format_button(
                "align-justify",
                "两端",
                "两端对齐 (Ctrl+J)",
                formatting.alignment == Alignment::Justify,
                cx,
                |editor, window, cx| {
                    editor.align_justify(&editor_actions::AlignJustify, window, cx)
                },
            ))
            .child(div().flex_1())
            .child(self.format_button(
                "zoom-out",
                "−",
                "缩小 (Ctrl+-)",
                false,
                cx,
                |editor, window, cx| editor.zoom_out(&editor_actions::ZoomOut, window, cx),
            ))
            .child(
                div()
                    .w(px(44.))
                    .text_center()
                    .text_sm()
                    .child(format!("{}%", (zoom * 100.0).round())),
            )
            .child(self.format_button(
                "zoom-in",
                "+",
                "放大 (Ctrl+=)",
                false,
                cx,
                |editor, window, cx| editor.zoom_in(&editor_actions::ZoomIn, window, cx),
            ))
    }

    fn format_button(
        &self,
        id: &'static str,
        label: &'static str,
        tooltip: &'static str,
        selected: bool,
        cx: &mut Context<Self>,
        command: impl Fn(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .label(label)
            .tooltip(tooltip)
            .selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor
                    .update(cx, |editor, cx| command(editor, window, cx));
                this.focus_editor(window, cx);
            }))
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let format = self
            .file
            .as_ref()
            .map_or("Kernova 文档", |file| format_label(file.format));
        h_flex()
            .px_3()
            .py_1()
            .gap_4()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(format!(
                "第 {} 页，共 {} 页",
                editor.current_page(),
                editor.page_count()
            ))
            .child(format!("{} 字", editor.word_count()))
            .when(editor.undo_origin() == Some(Origin::Mcp), |row| {
                row.child("上一次修改来自 MCP，按 Ctrl+Z 可撤销")
            })
            .child(div().flex_1())
            .when(self.busy, |row| row.child("正在处理…"))
            .when_some(self.mcp.status(), |row, status| row.child(status))
            .child(
                Button::new("connect-agents")
                    .ghost()
                    .xsmall()
                    .label("连接 AI 智能体…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.connect_agents(&ConnectAgents, window, cx)
                    })),
            )
            .child(format)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        v_flex()
            .key_context(CONTEXT)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::new_document))
            .on_action(cx.listener(Self::open_document))
            .on_action(cx.listener(Self::save_document))
            .on_action(cx.listener(Self::save_document_as))
            .on_action(cx.listener(Self::connect_agents))
            .on_drop(cx.listener(Self::on_drop))
            .child(self.toolbar(cx))
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            .child(self.status_bar(cx))
    }
}

fn format_label(format: Format) -> &'static str {
    match format {
        Format::Native => "Kernova 文档",
        Format::Docx => "Word 文档",
        Format::Markdown => "Markdown",
    }
}

fn default_directory() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|home| {
            let documents = home.join("Documents");
            if documents.is_dir() { documents } else { home }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}
