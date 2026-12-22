//! The start page, as Word, Excel and PowerPoint show one: Kernova opened
//! without a file shows it in place of a blank document. At the top a blank
//! document, workbook or presentation; below, the files used lately, of all
//! three kinds, newest first, each with its kind's icon; and 打开其他文件,
//! or a file dropped on the page. Choosing one opens its window and closes
//! the start page; closing the start page quits.
//!
//! The pieces the windows' 文件 pages share are here too: the three 新建
//! buttons, and the list of files used lately.

use crate::state;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_format::FileKind;
use neo_look::{BODY, CAPTION, HEADING, TypeScale as _};
use neo_ui::Button;
use neo_ui::chrome::Titlebar;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

actions!(
    kernova_start,
    [StartBlankDocument, StartNewDocument, StartOpenOther]
);

const CONTEXT: &str = "StartPage";

pub(crate) fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    cx.bind_keys([
        KeyBinding::new(key("cmd-n", "ctrl-n"), StartNewDocument, Some(CONTEXT)),
        KeyBinding::new(key("cmd-o", "ctrl-o"), StartOpenOther, Some(CONTEXT)),
        // As in Word, Escape on the start page is a blank document.
        KeyBinding::new("escape", StartBlankDocument, Some(CONTEXT)),
    ]);
}

// ----- The three kinds of file ----------------------------------------------------

/// What 新建 makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewKind {
    Document,
    Workbook,
    Presentation,
}

impl NewKind {
    pub(crate) const ALL: [NewKind; 3] = [Self::Document, Self::Workbook, Self::Presentation];

    fn id(self) -> &'static str {
        match self {
            Self::Document => "new-blank",
            Self::Workbook => "new-workbook",
            Self::Presentation => "new-presentation",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Document => "空白文档",
            Self::Workbook => "空白工作簿",
            Self::Presentation => "空白演示文稿",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Document => IconName::File,
            Self::Workbook => IconName::FileSpreadsheet,
            Self::Presentation => IconName::Presentation,
        }
    }
}

/// Opens a window with a blank file of the kind.
pub(crate) fn open_new(kind: NewKind, cx: &mut App) {
    match kind {
        NewKind::Document => crate::workspace::open_window(cx).detach_and_log_err(cx),
        NewKind::Workbook => crate::workbook::open_window(cx).detach_and_log_err(cx),
        NewKind::Presentation => crate::slides::open_window(cx).detach_and_log_err(cx),
    }
}

/// 新建's three buttons, in the same order everywhere: a blank document,
/// workbook and presentation. `own` is the kind of the window they are in,
/// which Ctrl+N makes; the others open in a window of their own.
pub(crate) fn new_buttons(
    own: Option<NewKind>,
    pick: impl Fn(NewKind, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    h_flex().gap_3().children(NewKind::ALL.map(|kind| {
        let pick = pick.clone();
        let tooltip = match own {
            Some(own) if own == kind => format!("{} (Ctrl+N)", kind.label()),
            Some(_) => format!("在新窗口中新建{}", kind.label()),
            None => format!("新建{}", kind.label()),
        };
        Button::new(kind.id())
            .outline()
            .accessibility_label(kind.label())
            .tooltip(tooltip)
            .h(rems(7.))
            .w(rems(10.))
            .child(
                v_flex()
                    .items_center()
                    .gap_3()
                    .child(gpui_kit::component::Icon::new(kind.icon()).size_8())
                    .child(kind.label()),
            )
            .on_click(move |_, window, cx| pick(kind, window, cx))
    }))
}

/// The icon of a file's kind, by its name.
fn kind_icon(path: &Path) -> IconName {
    match FileKind::from_path(path) {
        Some(FileKind::Workbook) => IconName::FileSpreadsheet,
        Some(FileKind::Presentation) => IconName::Presentation,
        _ => IconName::FileText,
    }
}

// ----- The files used lately ----------------------------------------------------

/// A file in a list of those used lately, as last looked at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecentShown {
    pub(crate) path: PathBuf,
    /// When it was last changed, or `None` while it is being looked at.
    pub(crate) modified: Option<Modified>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Modified {
    At(String),
    /// The file is no longer there.
    Missing,
}

impl RecentShown {
    /// Each file used lately, before it is looked at.
    pub(crate) fn listed(cx: &App) -> Vec<RecentShown> {
        state::current(cx)
            .recent
            .paths()
            .iter()
            .map(|path| RecentShown {
                path: path.clone(),
                modified: None,
            })
            .collect()
    }

    fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }

    fn folder(&self) -> String {
        self.path
            .parent()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default()
    }

    pub(crate) fn missing(&self) -> bool {
        self.modified == Some(Modified::Missing)
    }

    /// An id that stays with the file, wherever it is in the list.
    pub(crate) fn id(&self, part: &str) -> SharedString {
        let mut hasher = DefaultHasher::new();
        self.path.hash(&mut hasher);
        format!("recent-{part}-{:x}", hasher.finish()).into()
    }
}

/// When a file was last changed, as Word lists it: `2026/12/21 7:13`, in
/// the local time.
fn modified_text(at: SystemTime) -> Option<String> {
    let at = jiff::Timestamp::try_from(at).ok()?;
    let zoned = at.to_zoned_datetime(jiff::tz::TimeZone::system());
    Some(zoned.strftime("%Y/%-m/%-d %-H:%M").to_string())
}

/// Looks at each file: when it was changed, or that it is gone.
pub(crate) fn look_at(paths: Vec<PathBuf>) -> Vec<RecentShown> {
    paths
        .into_iter()
        .map(|path| {
            let modified = match std::fs::metadata(&path) {
                Ok(metadata) if metadata.is_file() => metadata
                    .modified()
                    .ok()
                    .and_then(modified_text)
                    .map_or(Modified::At(String::new()), Modified::At),
                _ => Modified::Missing,
            };
            RecentShown {
                path,
                modified: Some(modified),
            }
        })
        .collect()
}

/// A file in the list: its kind's icon, its name and folder, when it was
/// changed or that it is gone, and a button that takes it out of the list.
pub(crate) fn recent_row(
    shown: &RecentShown,
    muted: Hsla,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = shown.name();
    let folder = shown.folder();
    let missing = shown.missing();
    let when = match &shown.modified {
        Some(Modified::At(when)) => when.clone(),
        Some(Modified::Missing) => "找不到文件".into(),
        None => String::new(),
    };
    let said = if missing {
        format!("{name}，{folder}，找不到文件")
    } else {
        format!("{name}，{folder}")
    };
    h_flex()
        .w_full()
        .gap_1()
        .child(
            Button::new(shown.id("open"))
                .ghost()
                .icon(if missing {
                    IconName::FileX
                } else {
                    kind_icon(&shown.path)
                })
                .accessibility_label(said)
                .tooltip(shown.path.display().to_string())
                .flex_1()
                .min_w_0()
                .h(rems(3.25))
                .justify_start()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_4()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .child(
                                    div()
                                        .text_size(BODY)
                                        .truncate()
                                        .when(missing, |name| name.text_color(muted))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_caption()
                                        .text_color(muted)
                                        .truncate()
                                        .child(folder),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(CAPTION)
                                .text_color(muted)
                                .child(when),
                        ),
                )
                .on_click(open),
        )
        .child(
            Button::new(shown.id("remove"))
                .ghost()
                .small()
                .icon(IconName::X)
                .accessibility_label("从列表中删除")
                .tooltip("从列表中删除")
                .on_click(remove),
        )
        .into_any_element()
}

// ----- The start page --------------------------------------------------------------

/// Opens the start page in a window of its own, in the middle of the
/// screen; it leaves where the document window was alone.
pub(crate) fn open_start_window(
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<StartPage>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(980.), px(680.)), cx)),
        titlebar: Some(crate::workspace::titlebar_options()),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(560.), px(420.))),
        app_id: Some("kernova".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| StartPage::new(window, cx))
    })
}

pub(crate) struct StartPage {
    pub(crate) recent: Vec<RecentShown>,
    focus: FocusHandle,
    /// Set once a file or a blank one is opening: the start page closes
    /// once its window is there.
    leaving: bool,
    _subscriptions: Vec<Subscription>,
}

impl StartPage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The look follows the system from light to dark and back.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            let mode = crate::workspace::system_mode(window.appearance());
            if neo_look::chosen(cx).mode() != mode {
                neo_look::choose(neo_look::chosen(cx).with_mode(mode), cx);
                cx.refresh_windows();
            }
        });
        let mut this = StartPage {
            recent: Vec::new(),
            focus,
            leaving: false,
            _subscriptions: vec![appearance],
        };
        this.refresh_recent(cx);
        this
    }

    /// Lists the files used lately at once, then when each was changed.
    fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        self.recent = RecentShown::listed(cx);
        let paths: Vec<PathBuf> = self.recent.iter().map(|shown| shown.path.clone()).collect();
        let task = cx.background_spawn(async move { look_at(paths) });
        cx.spawn(async move |this, cx| {
            let shown = task.await;
            let _ = this.update(cx, |this, cx| {
                let same = this.recent.len() == shown.len()
                    && this
                        .recent
                        .iter()
                        .zip(&shown)
                        .all(|(listed, looked)| listed.path == looked.path);
                if same {
                    this.recent = shown;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Closes the start page once another window is open, so that Kernova
    /// does not quit in between.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        self.leaving = true;
        let windows = cx.windows().len();
        cx.spawn_in(window, async move |_, cx| {
            for _ in 0..200 {
                let opened = cx
                    .update(|_, cx| cx.windows().len() > windows)
                    .unwrap_or(true);
                if opened {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
    }

    pub(crate) fn pick(&mut self, kind: NewKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        open_new(kind, cx);
        self.leave(window, cx);
    }

    /// Opens a file in a window of its kind; a file that is gone is shown
    /// as gone and stays in the list until taken out.
    pub(crate) fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        if !path.is_file() {
            if let Some(shown) = self.recent.iter_mut().find(|shown| shown.path == path) {
                shown.modified = Some(Modified::Missing);
            }
            cx.notify();
            return;
        }
        crate::workbook::open_file(path, cx);
        self.leave(window, cx);
    }

    fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
        state::update(cx, |state| state.recent.remove(path));
        self.recent.retain(|shown| shown.path != path);
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update_in(cx, |this, window, cx| this.open_path(path, window, cx));
            }
        })
        .detach();
    }

    fn blank_document(
        &mut self,
        _: &StartBlankDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick(NewKind::Document, window, cx);
    }

    fn new_document(&mut self, _: &StartNewDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(NewKind::Document, window, cx);
    }

    fn open_other(&mut self, _: &StartOpenOther, window: &mut Window, cx: &mut Context<Self>) {
        self.browse(window, cx);
    }

    fn on_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.open_paths(paths.paths().to_vec(), window, cx);
    }

    /// Files dropped on the page, each in a window of its kind; the start
    /// page closes once the first is open.
    fn open_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let mut paths = paths.into_iter().filter(|path| path.is_file());
        let Some(first) = paths.next() else {
            return;
        };
        for path in paths {
            crate::workbook::open_file(path, cx);
        }
        self.open_path(first, window, cx);
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> Titlebar {
        let mark = gpui_kit::component::Icon::new(IconName::FilePlus)
            .size_5()
            .text_color(cx.theme().primary);
        let title = div()
            .id("start-title")
            .text_sm()
            .text_color(cx.theme().foreground)
            .child("开始");
        let titlebar = Titlebar::new("Kernova", mark)
            .navigation(false)
            .mode_toggle(false)
            .center(title);
        if !cfg!(target_os = "linux") {
            return titlebar;
        }
        titlebar
            .on_minimize(|window, _| window.minimize_window())
            .on_maximize(|window, _| window.zoom_window())
            .on_close(|window, _| window.remove_window())
    }
}

impl Focusable for StartPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for StartPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, background, foreground) = (
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.foreground,
        );
        let page = cx.entity().downgrade();
        let new = new_buttons(None, {
            let page = page.clone();
            move |kind, window, cx| {
                let _ = page.update(cx, |this, cx| this.pick(kind, window, cx));
            }
        });
        let rows: Vec<AnyElement> = self
            .recent
            .iter()
            .map(|shown| {
                let (open, remove) = (shown.path.clone(), shown.path.clone());
                recent_row(
                    shown,
                    muted,
                    cx.listener(move |this, _, window, cx| {
                        this.open_path(open.clone(), window, cx)
                    }),
                    cx.listener(move |this, _, _, cx| this.forget(&remove, cx)),
                )
            })
            .collect();
        let heading = |text: &'static str| div().text_size(HEADING).child(text);
        v_flex()
            .id("start-page")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(background)
            .text_color(foreground)
            .on_action(cx.listener(Self::blank_document))
            .on_action(cx.listener(Self::new_document))
            .on_action(cx.listener(Self::open_other))
            .on_drop(cx.listener(Self::on_drop))
            .child(self.title_bar(cx))
            .child(
                v_flex()
                    .id("start-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_10()
                    .py_8()
                    .gap_6()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(heading("新建"))
                            .child(new),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .max_w(rems(52.))
                            .child(
                                h_flex()
                                    .pb_1()
                                    .border_b_1()
                                    .border_color(border)
                                    .justify_between()
                                    .child(heading("最近使用"))
                                    .child(
                                        Button::new("open-other")
                                            .ghost()
                                            .icon(IconName::FolderOpen)
                                            .label("打开其他文件")
                                            .tooltip("打开其他文件 (Ctrl+O)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.browse(window, cx)
                                            })),
                                    ),
                            )
                            .when(rows.is_empty(), |list| {
                                list.child(
                                    div()
                                        .id("start-recent-empty")
                                        .py_3()
                                        .text_color(muted)
                                        .child(
                                            "最近没有打开过文件。点“打开其他文件”从文件夹里打开一个，或者把文件拖到这里。",
                                        )
                                        .test_support(),
                                )
                            })
                            .children(rows),
                    )
                    .test_support(),
            )
    }
}

#[cfg(test)]
mod tests;
