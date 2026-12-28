//! The main window: its title bar, the ribbon, the paginated editor and a
//! status bar, as Word lays them out, with opening and saving files.

mod assistant;
mod autosave;
mod backstage;
#[cfg(test)]
mod backstage_tests;
mod byline;
mod comments;
mod confirm;
mod context_menu;
mod export;
mod find_bar;
mod font_dialog;
mod link_dialog;
pub(crate) mod markdown;
mod outline;
mod page_numbers;
mod page_setup;
mod paragraph;
mod revisions;
mod ribbon;
#[cfg(test)]
mod saving_tests;
mod style_names;
mod styles;
mod title_bar;

pub(crate) use revisions::describe as describe_change;
pub(crate) use ribbon::font_options;
pub(crate) use styles::StylePaneLook;
pub(crate) use title_bar::titlebar_options;

use crate::assistant::{Sidebar, SidebarHost as _};
use find_bar::FindBar;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Document, Origin};
use kernova_editor::{Editor, EditorEvent};
use kernova_format::{FileStamp, Format};
use kernova_mcp::tools::PdfMarks;
use neo_ui::{Toast, ZoomControl};
use ribbon::{FormatControls, RibbonState, ToggleRibbon};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use styles::ToggleStylePane;

actions!(
    kernova,
    [
        NewDocument,
        OpenDocument,
        BrowseDocument,
        SaveDocument,
        SaveDocumentAs,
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
        ShowContextMenu,
        NewComment,
        GoToComment,
        LeaveComment,
        TrackChanges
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
            restored.unwrap_or_else(|| crate::state::centered(size(px(1100.), px(820.)), cx)),
        ),
        // The window draws its own title bar, neo-ui's.
        titlebar: Some(title_bar::titlebar_options()),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(480.), px(320.))),
        app_id: Some("kernova".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        // Tests open document windows too, from the start page and the
        // other windows' 新建; those keep no recovery copies.
        #[cfg(test)]
        return cx.new(|cx| Workspace::detached(window, cx));
        #[cfg(not(test))]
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
        crate::shortcuts::binding(0, NewDocument, CONTEXT, cx),
        // As in Word: Ctrl+O opens the backstage at 打开, Ctrl+F12 a
        // document from a folder at once, Ctrl+P the backstage at 打印.
        KeyBinding::new(key("cmd-o", "ctrl-o"), OpenDocument, Some(CONTEXT)),
        KeyBinding::new(
            key("cmd-shift-o", "ctrl-f12"),
            BrowseDocument,
            Some(CONTEXT),
        ),
        crate::shortcuts::binding(1, SaveDocument, CONTEXT, cx),
        // Word's: F12 saves as, Shift+F12 saves. Ctrl+Shift+S is Word's
        // 应用样式, which Kernova does not have.
        // On macOS, Cmd+Shift+S is Save As, as every Mac app has it.
        crate::shortcuts::binding(2, SaveDocumentAs, CONTEXT, cx),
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
        // Word's: a new comment, and to and fro between the text and the
        // comment on it.
        KeyBinding::new(key("cmd-alt-a", "ctrl-alt-m"), NewComment, Some(CONTEXT)),
        KeyBinding::new("alt-f12", GoToComment, Some(CONTEXT)),
        // Word's 修订.
        KeyBinding::new(
            key("cmd-shift-e", "ctrl-shift-e"),
            TrackChanges,
            Some(CONTEXT),
        ),
        // Word's 样式 pane.
        KeyBinding::new(
            key("cmd-alt-shift-s", "ctrl-alt-shift-s"),
            ToggleStylePane,
            Some(CONTEXT),
        ),
        KeyBinding::new("escape", LeaveComment, Some(comments::CONTEXT)),
    ]);
    markdown::bind_keys(cx);
    crate::assistant::bind_keys(CONTEXT, cx);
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
    /// A Word file has none: a document takes what it does not show along.
    dropped: Vec<String>,
    /// The file as it was when it was opened or saved here.
    stamp: Option<FileStamp>,
}

/// What to do once unsaved changes are dealt with.
#[derive(Clone)]
enum AfterSave {
    NewDocument,
    Open(Option<PathBuf>),
    Close,
}

pub struct Workspace {
    markdown: Option<markdown::Markdown>,
    editor: Entity<Editor>,
    file: Option<FileInfo>,
    /// Set once the user agreed to close, so the next close goes through.
    closing: bool,
    busy: bool,
    /// The file whose macros the person agreed to leave out.
    macros_agreed: Option<PathBuf>,
    /// The document's right-click menu, while it is open.
    context_menu: Option<neo_ui::PointMenu>,
    /// 文件's backstage view and its page, while it is open.
    backstage: Option<backstage::BackstagePage>,
    backstage_focus: FocusHandle,
    /// The pane of the document's styles, while it is open.
    style_pane: Option<Entity<styles::StylePane>>,
    /// What the PDF its pages make shows of comments and tracked changes.
    pdf_marks: PdfMarks,
    /// The 打开 page's list of the documents used lately.
    recent: Vec<backstage::RecentShown>,
    /// Remembers where the window is, a moment after it last moved.
    window_save: Option<Task<()>>,
    /// Where the window was last seen, for when the app quits.
    last_bounds: Option<WindowBounds>,
    format: FormatControls,
    ribbon: RibbonState,
    find_bar: FindBar,
    navigation: Option<usize>,
    sidebar: Sidebar,
    desk: Entity<crate::desk::Desk>,
    print_preview: Entity<crate::preview::Preview>,
    comments: Entity<comments::CommentCards>,
    change_card: Entity<revisions::ChangeCard>,
    /// Set while the status bar says that the last step is no tracked change.
    untracked: Option<Task<()>>,
    /// Where the unsaved document is copied for after a crash.
    recovery: Option<Arc<crate::recovery::RecoverySession>>,
    /// Whether the document changed since the last copy.
    unsaved_edits: bool,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    #[cfg_attr(test, allow(dead_code))]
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
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(Document::new(), cx);
            revisions::sign(&mut editor);
            editor
        });
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            match event {
                EditorEvent::Edited => {
                    this.unsaved_edits = true;
                    this.update_title(window, cx);
                }
                EditorEvent::EditRefused => this.tell_original(window, cx),
                EditorEvent::PictureError(message) => {
                    this.notify(Toast::warning(*message), window, cx)
                }
                EditorEvent::LeftUntracked => this.tell_untracked(cx),
                // Nothing here shows what the pointer is on.
                EditorEvent::ChangeHovered => return,
                _ => {}
            }
            this.sync_format_controls(cx);
            this.sync_ribbon(cx);
            cx.notify();
        });
        let change_card = cx.new(|cx| revisions::ChangeCard::new(&editor, window, cx));
        let comments = cx.new(|cx| comments::CommentCards::new(&editor, &change_card, window, cx));
        let format = FormatControls::new(window);
        let find_bar = FindBar::new(window, cx);
        // The look follows the system from light to dark and back, unless
        // light or dark was picked in 设置.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            crate::settings::system_appearance_changed(window, cx)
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
            markdown: None,
            editor,
            file: None,
            closing: false,
            busy: false,
            macros_agreed: None,
            context_menu: None,
            backstage: None,
            backstage_focus: cx.focus_handle(),
            pdf_marks: PdfMarks::default(),
            style_pane: None,
            recent: Vec::new(),
            window_save: None,
            last_bounds: None,
            format,
            ribbon: RibbonState::new(window, cx),
            find_bar,
            navigation: None,
            sidebar: Sidebar::new(cx),
            desk: crate::desk::Desk::register(window, cx, |this, cx, q| {
                if let Some(md) = &this.markdown {
                    return md
                        .input
                        .read(cx)
                        .value()
                        .lines()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            Some(format!("行 {} · {}", i + 1, crate::desk::excerpt(s, q)?))
                        })
                        .take(20)
                        .collect();
                }
                this.editor
                    .read(cx)
                    .document()
                    .all_paragraphs()
                    .enumerate()
                    .filter_map(|(i, (_, p))| {
                        Some(format!(
                            "段落 {} · {}",
                            i + 1,
                            crate::desk::excerpt(&p.text(), q)?
                        ))
                    })
                    .take(20)
                    .collect()
            }),
            print_preview: cx.new(|_| crate::preview::Preview::default()),
            comments,
            change_card,
            untracked: None,
            recovery: live
                .then(crate::recovery::RecoveryDir::for_user)
                .flatten()
                .and_then(|dir| dir.start_session().ok())
                .map(Arc::new),
            unsaved_edits: false,
            _subscriptions: vec![subscription, appearance, bounds, quitting],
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
        this.sync_format_controls(cx);
        crate::agents::join(window, cx);
        this
    }

    /// The name of the document's file, if it has one.
    pub(crate) fn file_name(&self) -> Option<String> {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
    }

    fn display_name(&self) -> String {
        self.file_name().unwrap_or_else(|| {
            if self.markdown.is_some() {
                "未命名.md".into()
            } else {
                "未命名文档".into()
            }
        })
    }

    fn update_title(&self, window: &mut Window, cx: &App) {
        let modified = if self.modified(cx) { "*" } else { "" };
        self.desk
            .read(cx)
            .label(format!("{}{}", self.display_name(), modified));
        window.set_window_title(&format!("{}{} - Kernova", self.display_name(), modified));
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        if let Some(md) = &self.markdown {
            md.focus(window, cx);
        } else {
            window.focus(&self.editor.focus_handle(cx), cx);
        }
    }

    fn notify(&self, toast: Toast, window: &mut Window, cx: &mut App) {
        window.push_notification(toast, cx);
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
        if self.closing || !self.modified(cx) {
            self.end_autosave();
            self.remember_window(window, cx);
            return true;
        }
        self.confirm_discard(AfterSave::Close, window, cx);
        false
    }

    /// Asks whether to save unsaved changes, then carries on with `next`.
    fn confirm_discard(&mut self, next: AfterSave, window: &mut Window, cx: &mut Context<Self>) {
        if !self.modified(cx) {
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
                self.document_replaced(cx);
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

    /// Another document is about to take the place of the open one: agents
    /// and the assistant know only the old one.
    fn document_replaced(&mut self, cx: &mut Context<Self>) {
        self.macros_agreed = None;
        self.markdown = None;
        crate::agents::file_replaced(cx);
        self.sidebar.file_replaced(cx);
    }

    // ----- Opening ---------------------------------------------------------

    fn new_document(&mut self, _: &NewDocument, window: &mut Window, cx: &mut Context<Self>) {
        if self.markdown.is_some() {
            markdown::open_new(cx);
            return;
        }
        self.confirm_discard(AfterSave::NewDocument, window, cx);
    }

    pub(crate) fn apply_template(
        &mut self,
        doc: Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |e, cx| {
            e.set_document(doc, cx);
            e.mark_modified(cx)
        });
        self.focus_editor(window, cx);
        self.update_title(window, cx);
        cx.notify();
    }
    /// Opens a file, asking first about unsaved changes.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if crate::slides::open_in_own_window(&path, cx) {
            return;
        }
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
            let _ = this.update_in(cx, |this, window, cx| {
                if !crate::slides::open_in_own_window(&path, cx) {
                    this.load(path, window, cx)
                }
            });
        })
        .detach();
    }

    fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.load_at(path, None, window, cx)
    }

    fn load_at(
        &mut self,
        path: PathBuf,
        anchor: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = path.clone();
            async move {
                let stamp = FileStamp::of(&path);
                kernova_format::open_with_source(&path)
                    .map(|(format, imported, source)| (format, imported, stamp, source))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok((format, imported, stamp, source)) => {
                        this.remember_recent(&path, cx);
                        this.file = Some(FileInfo {
                            path,
                            format,
                            dropped: if source.is_some() {
                                Vec::new()
                            } else {
                                format.lost_on_saving(&imported.warnings)
                            },
                            stamp,
                        });
                        this.document_replaced(cx);
                        this.editor
                            .update(cx, |editor, cx| editor.set_document(imported.document, cx));
                        if let Some(raw) = source {
                            this.start_markdown(&raw, false, window, cx);
                            if let Some(md) = &mut this.markdown {
                                md.initial_anchor = anchor;
                            }
                            return;
                        }
                        this.update_title(window, cx);
                        this.focus_editor(window, cx);
                        let told = if matches!(format, Format::Doc | Format::Docx) {
                            told_on_opening(&imported.kept, &imported.warnings)
                        } else {
                            let message = imported.warnings.join("\n");
                            (!message.is_empty())
                                .then(|| Toast::warning(message).title("部分内容未能完整导入"))
                        };
                        if let Some(told) = told {
                            this.notify(told, window, cx);
                        }
                    }
                    Err(error) => this.notify(
                        Toast::error(error.to_string()).title("无法打开文件"),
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
        let name = self
            .file
            .as_ref()
            .and_then(|file| file.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if self.markdown.is_some() {
                    "未命名.md".into()
                } else {
                    "未命名文档.knd".into()
                }
            });
        self.choose_save_path_as(&name, next, window, cx);
    }

    /// Asks where to save, with a name to start from.
    fn choose_save_path_as(
        &mut self,
        name: &str,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent().map(Path::to_path_buf))
            .unwrap_or_else(default_directory);
        let fallback = if self.markdown.is_some() {
            Format::Markdown
        } else {
            Format::Native
        };
        let path = cx.prompt_for_new_path(&directory, Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut path))) = path.await else {
                return;
            };
            let format = Format::from_path(&path).unwrap_or_else(|| {
                path.set_extension(fallback.extension());
                fallback
            });
            let _ = this.update_in(cx, |this, window, cx| {
                let file = FileInfo {
                    path,
                    format,
                    dropped: Vec::new(),
                    stamp: None,
                };
                this.write(file, next, window, cx)
            });
        })
        .detach();
    }

    /// Saves to `file`, first asking whether to where saving loses
    /// something: what could not be imported from the file it came from, or
    /// macros that a file of this kind cannot hold.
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
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(lost) = lost else {
            let macros_go = self.macros_agreed.as_ref() != Some(&file.path)
                && kernova_format::loses_macros(
                    &file.path,
                    file.format,
                    self.editor.read(cx).document(),
                );
            if macros_go {
                self.ask_about_macros(name, file, next, window, cx);
                return;
            }
            // The stamp of the file as this window last knew it.
            let known = self
                .file
                .as_ref()
                .filter(|current| same_file(&current.path, &file.path))
                .and_then(|current| current.stamp.clone());
            self.write_now(file, known, next, window, cx);
            return;
        };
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
                1 => {
                    let mut file = file.clone();
                    file.dropped.clear();
                    if let Some(current) = this.file.as_mut() {
                        current.dropped.clear();
                    }
                    this.write(file, next.clone(), window, cx)
                }
                _ => {}
            },
        );
    }

    fn ask_about_macros(
        &mut self,
        name: String,
        file: FileInfo,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = confirm::Question {
            title: format!("“{name}”里不能有宏"),
            detail: vec![
                "这个文档带着宏。Kernova 不运行宏，只替你留着；这种格式的文件放不下它们。".into(),
                "要留着宏，请存成 .docm。".into(),
            ],
            choices: vec![
                confirm::Choice::primary("存成 .docm…"),
                confirm::Choice::danger("去掉宏再保存"),
                confirm::Choice::normal("取消"),
            ],
            escape: Some(2),
        };
        self.ask(
            question,
            window,
            cx,
            move |this, answer, window, cx| match answer {
                0 => {
                    let name = file.path.with_extension("docm");
                    let name = name.file_name().unwrap_or_default().to_string_lossy();
                    this.choose_save_path_as(&name, next.clone(), window, cx)
                }
                1 => {
                    this.macros_agreed = Some(file.path.clone());
                    this.write(file.clone(), next.clone(), window, cx)
                }
                _ => {}
            },
        );
    }

    /// Another program changed the file since: saving would undo that.
    fn ask_about_other_changes(
        &mut self,
        file: FileInfo,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let question = confirm::Question {
            title: format!("“{name}”在别处改过了"),
            detail: vec![
                "在这里打开以后，别的程序又改了这个文件。现在保存会盖掉那边的改动。".into(),
            ],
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
                1 => this.write_now(file.clone(), None, next.clone(), window, cx),
                _ => {}
            },
        );
    }

    /// Saves without asking, unless the file is not what `known` says any
    /// more.
    fn write_now(
        &mut self,
        mut file: FileInfo,
        known: Option<FileStamp>,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        // Once written, the file holds what Kernova wrote.
        file.dropped.clear();
        let raw = self.markdown.as_ref().map(|md| md.snapshot(cx));
        if file.format != Format::Markdown {
            self.project_markdown(cx);
        }
        let editor = self.editor.read(cx);
        let (doc, revision) = (editor.document().clone(), editor.revision());
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = file.path.clone();
            async move {
                let Some(previous) = crate::versions::prepare(&path, known.as_ref())? else {
                    return Ok(None);
                };
                let saved = match &raw {
                    Some(text) if file.format == Format::Markdown => {
                        kernova_format::save_markdown_source(&path, text)?
                    }
                    _ => kernova_format::save(&path, file.format, &doc)?,
                };
                Ok(Some((saved, FileStamp::of(&path), previous.finish(), raw)))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<_, kernova_format::FormatError> = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(None) => this.ask_about_other_changes(file, next, window, cx),
                    Ok(Some((saved, stamp, warning, raw))) => {
                        if let Some(message) = warning {
                            this.notify(Toast::warning(message), window, cx);
                        }
                        this.remember_recent(&file.path, cx);
                        file.stamp = stamp;
                        let format = file.format;
                        // A conversion produces a separate document. Keep the
                        // Markdown buffer (and its pending edits) authoritative.
                        if raw.is_some() && format != Format::Markdown {
                            cx.notify();
                            let message = format!("已导出 {} 副本，Markdown 源文件仍在编辑。", format.name());
                            this.notify(Toast::info(message), window, cx);
                            return;
                        }
                        let lossy = raw.is_none() && !format.is_lossless();
                        let moved = this.file.as_ref().is_none_or(|old| old.path.parent() != file.path.parent());
                        this.file = Some(file.clone());
                        if let (Some(text), Some(md)) = (raw, &mut this.markdown) {
                            md.mark_saved(&text, cx);
                            this.unsaved_edits = true;
                            if moved {
                                this.markdown_moved(cx);
                            }
                        } else {
                            this.editor.update(cx, |editor, cx| editor.mark_saved(revision, cx));
                        }
                        this.update_title(window, cx);
                        // Changed meanwhile, as by the assistant: that is to
                        // be saved too before the document goes.
                        if next.is_some() && this.modified(cx) {
                            let known = file.stamp.clone();
                            return this.write_now(file, known, next, window, cx);
                        }
                        if lossy {
                            this.notify(
                                Toast::info(format!(
                                    "已保存为“{}”格式。该格式无法保留 Kernova 文档的全部格式，如需完整保留，请另存为 .knd 文件。",
                                    format_label(format)
                                )),
                                window,
                                cx,
                            );
                        }
                        if saved.signature_removed {
                            this.notify(
                                Toast::info(
                                    "这个文件有过数字签名。签名是给改动以前的内容签的，改了就不再有效，已经去掉。",
                                ),
                                window,
                                cx,
                            );
                        }
                        // The document stays open for them to decide.
                        if let Some(message) = saved.look_message("knd") {
                            this.notify(Toast::warning(message), window, cx);
                        } else if let Some(next) = next {
                            this.carry_on(next, window, cx);
                        }
                    }
                    Err(error) => {
                        this.notify(
                            Toast::error(error.to_string()).title("保存失败"),
                            window,
                            cx,
                        );
                        // What could not be saved is not to wait for a copy.
                        this.unsaved_edits = true;
                        this.autosave(cx);
                    }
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
        if !pictures.is_empty() && self.markdown.is_some() {
            self.picture_links(&pictures, window, cx);
        } else if !pictures.is_empty() {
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
                let before = this.editor.read(cx).revision();
                for (name, picture) in pictures {
                    match picture {
                        Some(picture) => this
                            .editor
                            .update(cx, |editor, cx| editor.insert_picture(picture, window, cx)),
                        None => unreadable.push(name),
                    }
                }
                if this.editor.read(cx).revision() != before {
                    this.editor.update(cx, |editor,cx| editor.select_previous_picture(window,cx));
                }
                if !unreadable.is_empty() {
                    this.notify(
                        Toast::error(format!(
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
    /// the AI tools connected, zoom and the file's format at the right.
    /// What only informs gives way first when the window narrows.
    fn status_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tracking = self.tracking_status(cx);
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
            .children(tracking)
            .children(self.untracked_status(cx))
            .when(roomy && editor.undo_origin() == Some(Origin::Mcp), |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child("上一次修改是外部 AI 工具做的，按 Ctrl+Z 可以撤销"),
                )
            })
            .child(div().flex_1())
            .when(self.busy, |row| {
                row.child(div().flex_shrink_0().child("正在处理…"))
            })
            .children(crate::agents::status(cx))
            .child(self.zoom_controls(roomy, cx))
            .when(wide, |row| row.child(div().flex_shrink_0().child(format)))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title_bar = self.title_bar(cx);
        v_flex()
            .key_context(if self.markdown.is_some() {
                markdown::CONTEXT
            } else {
                CONTEXT
            })
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::new_document))
            .on_action(cx.listener(Self::open_document))
            .on_action(cx.listener(Self::save_document))
            .on_action(cx.listener(Self::save_document_as))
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
            .on_action(cx.listener(Self::toggle_style_pane))
            .on_action(cx.listener(Self::show_print))
            .on_action(cx.listener(Self::browse_document))
            .on_action(cx.listener(Self::toggle_ribbon))
            .on_action(cx.listener(Self::close_document))
            .on_action(cx.listener(Self::show_context_menu))
            .on_action(cx.listener(Self::toggle_assistant))
            .on_action(cx.listener(Self::new_comment))
            .on_action(cx.listener(Self::go_to_comment))
            .on_action(cx.listener(Self::track_changes))
            .on_drop(cx.listener(Self::on_drop))
            .on_key_down(crate::desk::Desk::cycle)
            .child(title_bar)
            .children(crate::desk::Desk::bar(&self.desk, cx))
            .map(|this| match self.backstage {
                // 文件's backstage covers the ribbon, the document and the
                // status bar, as Word's does.
                Some(page) => this.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.backstage_view(page, window, cx)),
                ),
                None if self.markdown.is_some() => this.child(self.markdown_view(window, cx)),
                None => this
                    .child(self.ribbon(window, cx))
                    .children(self.find_bar(cx))
                    .child(
                        h_flex()
                            .size_full()
                            .flex_1()
                            .min_h_0()
                            .children(self.navigation_pane(cx))
                            .child(div().min_w_0().flex_1().h_full().child({
                                let main = self
                                    .sidebar
                                    .beside(
                                        self.beside_styles(
                                            div()
                                                .id("document-area")
                                                .relative()
                                                .size_full()
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    cx.listener(Self::document_right_click),
                                                )
                                                .child(self.editor.clone())
                                                .child(self.comments.clone())
                                                .child(self.change_card.clone())
                                                .test_support()
                                                .into_any_element(),
                                            cx,
                                        ),
                                    )
                                    .into_any_element();
                                self.desk.read(cx).beside(main, window, cx)
                            })),
                    )
                    .child(self.status_bar(window, cx))
                    .children(self.context_menu_layer()),
            })
    }
}

/// What to say when a file opens that holds more than shows here, or that
/// shows otherwise than in Office.
pub(crate) fn told_on_opening(kept: &[String], otherwise: &[String]) -> Option<Toast> {
    let mut lines = Vec::new();
    if !kept.is_empty() {
        lines.push(format!(
            "这里还不显示：{}。保存时会原样留在文件里。",
            kept.join("、")
        ));
    }
    lines.extend_from_slice(otherwise);
    let title = if kept.is_empty() {
        "有些内容和原来的样子不同"
    } else {
        "有些内容这里还看不到"
    };
    (!lines.is_empty()).then(|| Toast::info(lines.join("\n")).title(title))
}

/// Whether two paths name the same file, which need not exist yet.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

impl Workspace {
    /// Zoom out, the slider, zoom in and the zoom level, at the right of the
    /// status bar as in Word; the level goes back to 100%. The slider gives
    /// way when the window is narrow.
    fn zoom_controls(&self, roomy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        use kernova_editor::actions::{ZoomIn, ZoomOut, ZoomReset};
        let percent = self.editor.read(cx).zoom() * 100.;
        ZoomControl::new("zoom", percent)
            .range(
                kernova_editor::MIN_ZOOM * 100.,
                kernova_editor::MAX_ZOOM * 100.,
            )
            .centred_on(100.)
            .slider_shown(roomy)
            .shortcuts(Box::new(ZoomIn), Box::new(ZoomOut), Box::new(ZoomReset))
            .on_change(cx.listener(|this, asked: &f32, window, cx| {
                let by_key = window.last_input_was_keyboard();
                let now = this.editor.read(cx).zoom() * 100.;
                let percent = zoom_asked(now, *asked, by_key);
                this.editor
                    .update(cx, |editor, cx| editor.set_zoom(percent / 100., cx));
                // A click leaves the caret in the document, as in Word; the
                // keys stay on the control they move.
                if !by_key {
                    this.focus_editor(window, cx);
                }
            }))
    }
}

/// How far apart the zooms the editor keeps are, in per cent.
const ZOOM_GRAIN: f32 = 5.;

/// The zoom, in per cent, to give the editor when the status bar asks for
/// `asked` from `now`. The editor keeps zooms to the nearest 5%, so a key
/// that moves the slider by 1% goes on to the next of those that way, rather
/// than back to where it was.
pub(crate) fn zoom_asked(now: f32, asked: f32, by_key: bool) -> f32 {
    let kept = (asked / ZOOM_GRAIN).round() * ZOOM_GRAIN;
    if !by_key || (kept - now).abs() > 0.01 || (asked - now).abs() < 0.01 {
        return asked;
    }
    if asked > now {
        ((now + 0.01) / ZOOM_GRAIN).ceil() * ZOOM_GRAIN
    } else {
        ((now - 0.01) / ZOOM_GRAIN).floor() * ZOOM_GRAIN
    }
}

fn format_label(format: Format) -> &'static str {
    match format {
        Format::Native => "Kernova 文档",
        Format::Docx => "Word 文档",
        Format::Doc => "Word 97–2003",
        Format::Markdown => "Markdown",
    }
}

pub(crate) fn default_directory() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|home| {
            let documents = home.join("Documents");
            if documents.is_dir() { documents } else { home }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}
