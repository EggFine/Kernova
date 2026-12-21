//! The main window: its title bar, the ribbon, the paginated editor and a
//! status bar, as Word lays them out, with opening and saving files, and
//! answering MCP agents.

mod agent_dialog;
mod autosave;
mod backstage;
#[cfg(test)]
mod backstage_tests;
mod confirm;
mod context_menu;
mod export;
mod find_bar;
mod font_dialog;
mod link_dialog;
mod mcp;
mod page_setup;
mod paragraph;
mod ribbon;
mod title_bar;

use find_bar::FindBar;
use gpui_kit::assets::IconName;
use gpui_kit::base::{TestSupportExt as _, ValueMapping};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Document, Origin};
use kernova_editor::{Editor, EditorEvent};
use kernova_format::Format;
use mcp::McpLink;
use neo_ui::Button;
use ribbon::{FormatControls, RibbonState, ToggleRibbon};
use std::path::{Path, PathBuf};
use std::sync::Arc;

actions!(
    kernova,
    [
        NewDocument,
        OpenDocument,
        BrowseDocument,
        SaveDocument,
        SaveDocumentAs,
        ConnectAgents,
        Find,
        Replace,
        FindNext,
        FindPrevious,
        BrowseNext,
        BrowsePrevious,
        CloseFind,
        EditPageSetup,
        EditParagraph,
        EditFont,
        InsertLink,
        InsertPicture,
        ExportPdf,
        Print,
        CloseDocument,
        ShowContextMenu
    ]
);

const CONTEXT: &str = "Workspace";

/// Opens a Kernova window with an empty document.
pub fn open_window(cx: &mut App) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    // Where it was last time, if that is still on a screen.
    let displays: Vec<Bounds<Pixels>> = cx
        .displays()
        .iter()
        .map(|display| display.bounds())
        .collect();
    let restored = crate::state::current(cx)
        .window
        .and_then(|saved| saved.restore(&displays));
    let options = WindowOptions {
        window_bounds: Some(
            restored.unwrap_or_else(|| WindowBounds::centered(None, size(px(1100.), px(820.)), cx)),
        ),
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
        // As in Word: Ctrl+O opens the backstage at 打开, Ctrl+F12 a
        // document from a folder at once, Ctrl+P the backstage at 打印.
        KeyBinding::new(key("cmd-o", "ctrl-o"), OpenDocument, Some(CONTEXT)),
        KeyBinding::new(
            key("cmd-shift-o", "ctrl-f12"),
            BrowseDocument,
            Some(CONTEXT),
        ),
        KeyBinding::new(key("cmd-s", "ctrl-s"), SaveDocument, Some(CONTEXT)),
        // Word's: F12 saves as, Shift+F12 saves. Ctrl+Shift+S is Word's
        // 应用样式, which Kernova does not have.
        // On macOS, Cmd+Shift+S is Save As, as every Mac app has it.
        KeyBinding::new(key("cmd-shift-s", "f12"), SaveDocumentAs, Some(CONTEXT)),
        KeyBinding::new(key("cmd-s", "shift-f12"), SaveDocument, Some(CONTEXT)),
        KeyBinding::new(key("cmd-w", "ctrl-w"), CloseDocument, Some(CONTEXT)),
        KeyBinding::new("ctrl-f4", CloseDocument, Some(CONTEXT)),
        KeyBinding::new("shift-f10", ShowContextMenu, Some(CONTEXT)),
        KeyBinding::new("menu", ShowContextMenu, Some(CONTEXT)),
        KeyBinding::new(key("cmd-p", "ctrl-p"), Print, Some(CONTEXT)),
        KeyBinding::new(key("cmd-k", "ctrl-k"), InsertLink, Some(CONTEXT)),
        KeyBinding::new(key("cmd-d", "ctrl-d"), EditFont, Some(CONTEXT)),
        KeyBinding::new(key("cmd-f", "ctrl-f"), Find, Some(CONTEXT)),
        KeyBinding::new(key("cmd-alt-f", "ctrl-h"), Replace, Some(CONTEXT)),
        // Shift+F4 repeats the search, as in Word. F3 and Shift+F3 are
        // Word's AutoText and change of case.
        KeyBinding::new("shift-f4", FindNext, Some(CONTEXT)),
        KeyBinding::new("escape", CloseFind, Some(find_bar::CONTEXT)),
        KeyBinding::new(key("cmd-f1", "ctrl-f1"), ToggleRibbon, Some(CONTEXT)),
    ]);
    if cfg!(target_os = "macos") {
        // Cmd+G and Cmd+Shift+G find, as every Mac app does.
        cx.bind_keys([
            KeyBinding::new("cmd-g", FindNext, Some(CONTEXT)),
            KeyBinding::new("cmd-shift-g", FindPrevious, Some(CONTEXT)),
        ]);
    } else {
        // Word's: the next and the previous match while a search is going,
        // else the next and the previous page.
        cx.bind_keys([
            KeyBinding::new("ctrl-pagedown", BrowseNext, Some(CONTEXT)),
            KeyBinding::new("ctrl-pageup", BrowsePrevious, Some(CONTEXT)),
        ]);
    }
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
    /// The document's right-click menu, while it is open.
    context_menu: Option<context_menu::OpenMenu>,
    /// 文件's backstage view and its page, while it is open.
    backstage: Option<backstage::BackstagePage>,
    backstage_focus: FocusHandle,
    /// The 打开 page's list of the documents used lately.
    recent: Vec<backstage::RecentShown>,
    /// Remembers where the window is, a moment after it last moved.
    window_save: Option<Task<()>>,
    /// Where the window was last seen, for when the app quits.
    last_bounds: Option<WindowBounds>,
    format: FormatControls,
    ribbon: RibbonState,
    /// The zoom slider in the status bar, its value the zoom in per cent.
    zoom_slider: Entity<SliderState>,
    find_bar: FindBar,
    /// Where the unsaved document is copied for after a crash.
    recovery: Option<Arc<crate::recovery::RecoverySession>>,
    /// Whether the document changed since the last copy.
    unsaved_edits: bool,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(true, window, cx)
    }

    /// A window that keeps no recovery copies and does not listen for
    /// agents, for tests.
    #[cfg(test)]
    pub(crate) fn detached(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, window, cx)
    }

    /// `live` keeps recovery copies, offers to recover, and listens for agents.
    fn build(live: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| Editor::new(Document::new(), cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if *event == EditorEvent::Edited {
                this.unsaved_edits = true;
                this.update_title(window, cx);
            }
            this.sync_format_controls(window, cx);
            this.sync_ribbon(cx);
            this.sync_zoom_slider(window, cx);
            cx.notify();
        });
        let format = FormatControls::new(window, cx);
        let zoom_slider = cx.new(|_| {
            SliderState::new()
                .min(kernova_editor::MIN_ZOOM * 100.)
                .max(kernova_editor::MAX_ZOOM * 100.)
                .step(1.)
                .mapping(ValueMapping::custom(zoom_to_fraction, fraction_to_zoom))
                .default_value(100.)
        });
        let zoom_subscription = cx.subscribe_in(
            &zoom_slider,
            window,
            |this, _, event: &SliderEvent, _, cx| {
                let (SliderEvent::Change(SliderValue::Single(percent))
                | SliderEvent::Release(SliderValue::Single(percent))) = event
                else {
                    return;
                };
                let zoom = percent / 100.;
                this.editor
                    .update(cx, |editor, cx| editor.set_zoom(zoom, cx));
            },
        );
        let find_bar = FindBar::new(window, cx);
        // The look follows the system from light to dark and back.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            let mode = system_mode(window.appearance());
            if neo_look::chosen(cx).mode() != mode {
                neo_look::choose(neo_look::chosen(cx).with_mode(mode), cx);
                cx.refresh_windows();
            }
        });
        // Where the window is, for the next start.
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.remember_window_soon(window, cx)
        });
        // Quitting skips closing the window, so a move still waiting is
        // written now.
        let quitting = cx.on_app_quit(|this, cx| {
            if this.window_save.take().is_some()
                && let Some(bounds) = this.last_bounds
            {
                let saved = crate::state::SavedWindow::of(bounds);
                crate::state::update(cx, |state| state.window = Some(saved));
            }
            async {}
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
            context_menu: None,
            backstage: None,
            backstage_focus: cx.focus_handle(),
            recent: Vec::new(),
            window_save: None,
            last_bounds: None,
            format,
            ribbon: RibbonState::new(),
            zoom_slider,
            find_bar,
            recovery: live
                .then(crate::recovery::RecoveryDir::for_user)
                .flatten()
                .and_then(|dir| dir.start_session().ok())
                .map(Arc::new),
            unsaved_edits: false,
            _subscriptions: vec![
                subscription,
                zoom_subscription,
                appearance,
                bounds,
                quitting,
            ],
        };
        if live {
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
        }
        this.update_title(window, cx);
        this.sync_format_controls(window, cx);
        if live {
            this.start_mcp(window, cx);
        }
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

    /// Remembers where the window is, for the next start.
    fn remember_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.window_save = None;
        let saved = crate::state::SavedWindow::of(window.window_bounds());
        crate::state::update(cx, |state| state.window = Some(saved));
    }

    /// The same, once the window has stopped moving for a moment.
    fn remember_window_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.last_bounds = Some(window.window_bounds());
        self.window_save = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let _ = this.update_in(cx, |this, window, cx| this.remember_window(window, cx));
        }));
    }

    /// Ctrl+W: closes the window, asking about unsaved changes first.
    fn close_document(&mut self, _: &CloseDocument, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing || !self.editor.read(cx).is_modified() {
            self.end_autosave();
            self.remember_window(window, cx);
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
                self.remember_window(window, cx);
                self.closing = true;
                window.remove_window();
            }
        }
    }

    // ----- Opening ---------------------------------------------------------

    fn new_document(&mut self, _: &NewDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(AfterSave::NewDocument, window, cx);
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
                        this.remember_recent(&path, cx);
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
                        this.remember_recent(&file.path, cx);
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

    /// The status bar, as Word's: the page and the word count at the left,
    /// zoom at the right, then connecting agents and the file's format.
    /// What only informs gives way first when the window narrows.
    fn status_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let format = self
            .file
            .as_ref()
            .map_or("Kernova 文档", |file| format_label(file.format));
        let width = window.viewport_size().width;
        let rem = window.rem_size();
        let roomy = width >= rem * 40.;
        let wide = width >= rem * 56.;
        h_flex()
            .id("status-bar")
            .flex_shrink_0()
            .min_w_0()
            .overflow_hidden()
            .px_3()
            .py_0p5()
            .gap_3()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(div().flex_shrink_0().child(format!(
                "第 {} 页，共 {} 页",
                editor.current_page(),
                editor.page_count()
            )))
            .child(
                div()
                    .flex_shrink_0()
                    .child(format!("{} 个字", editor.word_count())),
            )
            .when(roomy && editor.undo_origin() == Some(Origin::Mcp), |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child("上一次修改来自 MCP，按 Ctrl+Z 可撤销"),
                )
            })
            .child(div().flex_1())
            .when(self.busy, |row| {
                row.child(div().flex_shrink_0().child("正在处理…"))
            })
            .when_some(self.mcp.status().filter(|_| roomy), |row, status| {
                row.child(div().min_w_0().truncate().child(status))
            })
            .child(self.zoom_controls(roomy, cx))
            .child(
                Button::new("connect-agents")
                    .ghost()
                    .xsmall()
                    .label("连接 AI 智能体…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.connect_agents(&ConnectAgents, window, cx)
                    })),
            )
            .when(wide, |row| row.child(div().flex_shrink_0().child(format)))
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
            .on_action(cx.listener(Self::browse_next))
            .on_action(cx.listener(Self::browse_previous))
            .on_action(cx.listener(Self::close_find))
            .on_action(cx.listener(Self::edit_page_setup))
            .on_action(cx.listener(Self::edit_paragraph))
            .on_action(cx.listener(Self::edit_font))
            .on_action(cx.listener(Self::insert_link))
            .on_action(cx.listener(Self::choose_picture))
            .on_action(cx.listener(Self::export_pdf))
            .on_action(cx.listener(Self::show_print))
            .on_action(cx.listener(Self::browse_document))
            .on_action(cx.listener(Self::toggle_ribbon))
            .on_action(cx.listener(Self::close_document))
            .on_action(cx.listener(Self::show_context_menu))
            .on_drop(cx.listener(Self::on_drop))
            .child(title_bar)
            .map(|this| match self.backstage {
                // 文件's backstage covers the ribbon, the document and the
                // status bar, as Word's does.
                Some(page) => this.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.backstage_view(page, window, cx)),
                ),
                None => this
                    .child(self.ribbon(window, cx))
                    .children(self.find_bar(cx))
                    .child(
                        div()
                            .id("document-area")
                            .flex_1()
                            .min_h_0()
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(Self::document_right_click),
                            )
                            .child(self.editor.clone())
                            .test_support(),
                    )
                    .child(self.status_bar(window, cx))
                    .children(self.context_menu_layer()),
            })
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
    /// Keeps the zoom slider where the editor's zoom is.
    fn sync_zoom_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let percent = (self.editor.read(cx).zoom() * 100.).round();
        self.zoom_slider.update(cx, |slider, cx| {
            if slider.value() != SliderValue::Single(percent) {
                slider.set_value(percent, window, cx);
            }
        });
    }

    /// Zoom out, the slider, zoom in and the zoom level, at the right of the
    /// status bar as in Word. The slider gives way when the window is narrow.
    fn zoom_controls(&self, roomy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.editor.read(cx).zoom();
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                Button::new("zoom-out")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Minus)
                    .accessibility_label("缩小")
                    .tooltip("缩小 (Ctrl+-)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.zoom_out(&kernova_editor::actions::ZoomOut, window, cx)
                        });
                        this.focus_editor(window, cx);
                    })),
            )
            .when(roomy, |row| {
                row.child(
                    div()
                        .w(rems(6.))
                        .child(neo_ui::slider(&self.zoom_slider).accessibility_label("缩放")),
                )
            })
            .child(
                Button::new("zoom-in")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .accessibility_label("放大")
                    .tooltip("放大 (Ctrl+=)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.zoom_in(&kernova_editor::actions::ZoomIn, window, cx)
                        });
                        this.focus_editor(window, cx);
                    })),
            )
            .child(
                Button::new("zoom-reset")
                    .ghost()
                    .xsmall()
                    .label(format!("{}%", (zoom * 100.0).round()))
                    .accessibility_label("缩放级别")
                    .tooltip("缩放到 100% (Ctrl+0)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.zoom_reset(&kernova_editor::actions::ZoomReset, window, cx)
                        });
                        this.focus_editor(window, cx);
                    })),
            )
    }
}

/// Where a zoom, in per cent, sits along the status bar's slider: as in
/// Word, 100% in the middle, the least zoom at the left end and the most at
/// the right, evenly on either side of the middle.
pub(crate) fn zoom_to_fraction(percent: f32) -> f32 {
    let (least, most) = (
        kernova_editor::MIN_ZOOM * 100.,
        kernova_editor::MAX_ZOOM * 100.,
    );
    if percent <= 100. {
        0.5 * (percent - least) / (100. - least)
    } else {
        0.5 + 0.5 * (percent - 100.) / (most - 100.)
    }
    .clamp(0., 1.)
}

/// The zoom, in per cent, at a point along the slider: the inverse of
/// [`zoom_to_fraction`].
pub(crate) fn fraction_to_zoom(fraction: f32) -> f32 {
    let (least, most) = (
        kernova_editor::MIN_ZOOM * 100.,
        kernova_editor::MAX_ZOOM * 100.,
    );
    let fraction = fraction.clamp(0., 1.);
    if fraction <= 0.5 {
        least + (100. - least) * fraction / 0.5
    } else {
        100. + (most - 100.) * (fraction - 0.5) / 0.5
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
