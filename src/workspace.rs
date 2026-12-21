//! The main window: its title bar, the toolbar, the paginated editor and a
//! status bar, with opening and saving files, and answering MCP agents.

mod agent_dialog;
mod autosave;
mod confirm;
mod export;
mod find_bar;
mod link_dialog;
mod mcp;
mod page_setup;
mod paragraph;
mod title_bar;
mod toolbar;

use find_bar::FindBar;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Document, Origin};
use kernova_editor::{Editor, EditorEvent};
use kernova_format::Format;
use mcp::McpLink;
use neo_ui::Button;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use toolbar::FormatControls;

actions!(
    kernova,
    [
        NewDocument,
        OpenDocument,
        SaveDocument,
        SaveDocumentAs,
        ConnectAgents,
        Find,
        Replace,
        FindNext,
        FindPrevious,
        CloseFind,
        EditPageSetup,
        EditParagraph,
        InsertLink,
        InsertPicture,
        ExportPdf,
        Print
    ]
);

const CONTEXT: &str = "Workspace";

/// Opens a Kernova window with an empty document.
pub fn open_window(cx: &mut App) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1100.), px(820.)), cx)),
        // The window draws its own title bar, neo-ui's.
        titlebar: Some(title_bar::titlebar_options()),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(480.), px(320.))),
        app_id: Some("kernova".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| Workspace::new(window, cx))
    })
}

/// The look's mode for the system's appearance.
pub fn system_mode(appearance: WindowAppearance) -> neo_look::Mode {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => neo_look::Mode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => neo_look::Mode::Light,
    }
}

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
        KeyBinding::new(key("cmd-p", "ctrl-p"), Print, Some(CONTEXT)),
        KeyBinding::new(key("cmd-k", "ctrl-k"), InsertLink, Some(CONTEXT)),
        KeyBinding::new(key("cmd-f", "ctrl-f"), Find, Some(CONTEXT)),
        KeyBinding::new(key("cmd-alt-f", "ctrl-h"), Replace, Some(CONTEXT)),
        KeyBinding::new(key("cmd-g", "f3"), FindNext, Some(CONTEXT)),
        KeyBinding::new(key("cmd-shift-g", "shift-f3"), FindPrevious, Some(CONTEXT)),
        KeyBinding::new("escape", CloseFind, Some(find_bar::CONTEXT)),
    ]);
}

/// The file a document came from or was saved to.
#[derive(Clone, Debug)]
struct FileInfo {
    path: PathBuf,
    format: Format,
    /// What could not be imported from the file, which saving over it
    /// would lose; empty once the person agreed to that or saved elsewhere.
    dropped: Vec<String>,
}

/// What to do once unsaved changes are dealt with.
#[derive(Clone)]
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
    format: FormatControls,
    find_bar: FindBar,
    /// Where the unsaved document is copied for after a crash.
    recovery: Option<Arc<crate::recovery::RecoverySession>>,
    /// Whether the document changed since the last copy.
    unsaved_edits: bool,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| Editor::new(Document::new(), cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if *event == EditorEvent::Edited {
                this.unsaved_edits = true;
                this.update_title(window, cx);
            }
            this.sync_format_controls(window, cx);
            cx.notify();
        });
        let doc = editor.read(cx).document().clone();
        let format = FormatControls::new(&doc, window, cx);
        let find_bar = FindBar::new(window, cx);
        // The look follows the system from light to dark and back.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            let mode = system_mode(window.appearance());
            if neo_look::chosen(cx).mode() != mode {
                neo_look::choose(neo_look::chosen(cx).with_mode(mode), cx);
                cx.refresh_windows();
            }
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
            format,
            find_bar,
            recovery: crate::recovery::RecoveryDir::for_user()
                .and_then(|dir| dir.start_session().ok())
                .map(Arc::new),
            unsaved_edits: false,
            _subscriptions: vec![subscription, appearance],
        };
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(autosave::INTERVAL).await;
                if this.update(cx, |this, cx| this.autosave(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.defer_in(window, Self::offer_recovery);
        this.update_title(window, cx);
        this.sync_format_controls(window, cx);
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
            self.end_autosave();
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
        let question = confirm::Question {
            title: format!("是否保存对“{}”的更改？", self.display_name()),
            detail: vec!["如果不保存，所做的更改将会丢失。".into()],
            choices: vec![
                confirm::Choice::primary("保存"),
                confirm::Choice::normal("不保存"),
                confirm::Choice::normal("取消"),
            ],
            escape: Some(2),
        };
        self.ask(
            question,
            window,
            cx,
            move |this, answer, window, cx| match answer {
                0 => this.save(Some(next.clone()), window, cx),
                1 => this.carry_on(next.clone(), window, cx),
                _ => {}
            },
        );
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
                self.end_autosave();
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
                        this.file = Some(FileInfo {
                            path,
                            format,
                            dropped: imported.warnings.clone(),
                        });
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
                let file = FileInfo {
                    path,
                    format,
                    dropped: Vec::new(),
                };
                this.write(file, next, window, cx)
            });
        })
        .detach();
    }

    /// Saves to `file`, first asking whether to, if it is the file the
    /// document came from and saving would lose what could not be imported.
    fn write(
        &mut self,
        file: FileInfo,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lost = self
            .file
            .as_ref()
            .filter(|current| !current.dropped.is_empty() && same_file(&current.path, &file.path))
            .map(|current| current.dropped.clone());
        let Some(lost) = lost else {
            self.write_now(file, next, window, cx);
            return;
        };
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut detail = vec!["打开这个文件时，以下内容没有导入 Kernova：".to_owned()];
        detail.extend(lost.iter().map(|line| format!("· {line}")));
        detail.push("保存到原文件后，这些内容将永久丢失。建议另存为新文件，保留原文件。".into());
        let question = confirm::Question {
            title: format!("覆盖“{name}”会丢失其中未能导入的内容"),
            detail,
            choices: vec![
                confirm::Choice::primary("另存为…"),
                confirm::Choice::danger("仍然覆盖"),
                confirm::Choice::normal("取消"),
            ],
            escape: Some(2),
        };
        self.ask(
            question,
            window,
            cx,
            move |this, answer, window, cx| match answer {
                0 => this.choose_save_path(next.clone(), window, cx),
                1 => this.write_now(file.clone(), next.clone(), window, cx),
                _ => {}
            },
        );
    }

    fn write_now(
        &mut self,
        mut file: FileInfo,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Once written, the file holds what Kernova wrote.
        file.dropped.clear();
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

    /// Opens a dropped document, or inserts dropped pictures at the cursor.
    fn on_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let is_picture = |path: &Path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .and_then(kernova_document::ImageFormat::from_extension)
                .is_some()
        };
        let pictures: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|path| is_picture(path))
            .cloned()
            .collect();
        if !pictures.is_empty() {
            self.insert_pictures(pictures, window, cx);
        } else if let Some(path) = paths.paths().first() {
            self.open_path(path.clone(), window, cx);
        }
    }

    fn choose_picture(&mut self, _: &InsertPicture, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("插入".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.insert_pictures(paths, window, cx)
            });
        })
        .detach();
    }

    /// Reads pictures from files and inserts them at the cursor, in order.
    fn insert_pictures(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn(async move {
            paths
                .into_iter()
                .map(|path| {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let picture = std::fs::read(&path)
                        .ok()
                        .and_then(kernova_document::ImageData::from_bytes);
                    (name, picture)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let pictures = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut unreadable = Vec::new();
                for (name, picture) in pictures {
                    match picture {
                        Some(picture) => this
                            .editor
                            .update(cx, |editor, cx| editor.insert_picture(picture, window, cx)),
                        None => unreadable.push(name),
                    }
                }
                if !unreadable.is_empty() {
                    this.notify(
                        Notification::error(format!(
                            "“{}”不是 Kernova 能识别的图片。可以插入 PNG、JPEG、GIF、BMP、WebP 图片。",
                            unreadable.join("”“")
                        ))
                        .title("无法插入图片"),
                        window,
                        cx,
                    );
                }
                this.focus_editor(window, cx);
            });
        })
        .detach();
    }

    // ----- Rendering -------------------------------------------------------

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
            .child(self.zoom_controls(cx))
            .child(
                Button::new("page-setup")
                    .ghost()
                    .xsmall()
                    .label(self.page_label(cx))
                    .tooltip("页面设置…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.edit_page_setup(&EditPageSetup, window, cx)
                    })),
            )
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
        let title_bar = self.title_bar(window, cx);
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
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::close_find))
            .on_action(cx.listener(Self::edit_page_setup))
            .on_action(cx.listener(Self::edit_paragraph))
            .on_action(cx.listener(Self::insert_link))
            .on_action(cx.listener(Self::choose_picture))
            .on_action(cx.listener(Self::export_pdf))
            .on_action(cx.listener(Self::print))
            .on_drop(cx.listener(Self::on_drop))
            .child(title_bar)
            .child(self.toolbar(cx))
            .children(self.find_bar(cx))
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            .child(self.status_bar(cx))
    }
}

/// Whether two paths name the same file, which need not exist yet.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

impl Workspace {
    /// Zoom out, the zoom level and zoom in, at the right of the status bar
    /// as in Word.
    fn zoom_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.editor.read(cx).zoom();
        h_flex()
            .child(
                Button::new("zoom-out")
                    .ghost()
                    .xsmall()
                    .label("−")
                    .accessibility_label("缩小")
                    .tooltip("缩小 (Ctrl+-)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.zoom_out(&kernova_editor::actions::ZoomOut, window, cx)
                        });
                        this.focus_editor(window, cx);
                    })),
            )
            .child(
                Button::new("zoom-reset")
                    .ghost()
                    .xsmall()
                    .label(format!("{}%", (zoom * 100.0).round()))
                    .tooltip("还原为 100% (Ctrl+0)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.zoom_reset(&kernova_editor::actions::ZoomReset, window, cx)
                        });
                        this.focus_editor(window, cx);
                    })),
            )
            .child(
                Button::new("zoom-in")
                    .ghost()
                    .xsmall()
                    .label("+")
                    .accessibility_label("放大")
                    .tooltip("放大 (Ctrl+=)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.zoom_in(&kernova_editor::actions::ZoomIn, window, cx)
                        });
                        this.focus_editor(window, cx);
                    })),
            )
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
