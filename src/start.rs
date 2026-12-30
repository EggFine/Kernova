//! The start page, as Word, Excel and PowerPoint show one: Kernova opened
//! without a file shows it in place of a blank document. At the top a blank
//! document, workbook, presentation or Markdown file; below, recent files of all
//! kinds, newest first, each with its kind's icon; and 打开其他文件,
//! or a file dropped on the page. Choosing one opens its window and closes
//! the start page; closing the start page quits.
//!
//! The pieces the windows' 文件 pages share are here too: the 新建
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
    crate::shortcuts::register(cx, |cx| {
        cx.bind_keys([crate::shortcuts::binding(0, StartNewDocument, CONTEXT, cx)]);
    });
    cx.bind_keys([
        KeyBinding::new(key("cmd-o", "ctrl-o"), StartOpenOther, Some(CONTEXT)),
        // As in Word, Escape on the start page is a blank document.
        KeyBinding::new("escape", StartBlankDocument, Some(CONTEXT)),
    ]);
}

// ----- The kinds of file ----------------------------------------------------

/// What 新建 makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewKind {
    Document,
    Workbook,
    Presentation,
    Markdown,
    Text,
}

impl NewKind {
    pub(crate) const ALL: [NewKind; 5] = [
        Self::Document,
        Self::Workbook,
        Self::Presentation,
        Self::Markdown,
        Self::Text,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Document => "new-blank",
            Self::Workbook => "new-workbook",
            Self::Presentation => "new-presentation",
            Self::Markdown => "new-markdown",
            Self::Text => "new-text",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Document => "空白文档",
            Self::Workbook => "空白工作簿",
            Self::Presentation => "空白演示文稿",
            Self::Markdown => "Markdown",
            Self::Text => "新建文本",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Document => IconName::File,
            Self::Workbook => IconName::FileSpreadsheet,
            Self::Presentation => IconName::Presentation,
            Self::Markdown => IconName::FileCode,
            Self::Text => IconName::FileText,
        }
    }
}

/// Opens a window with a blank file of the kind.
pub(crate) fn open_new(kind: NewKind, cx: &mut App) {
    match kind {
        NewKind::Document => crate::workspace::open_window(cx).detach_and_log_err(cx),
        NewKind::Markdown => crate::workspace::markdown::open_new(cx),
        NewKind::Text => crate::workspace::text::open_new(cx),
        NewKind::Workbook => crate::workbook::open_window(cx).detach_and_log_err(cx),
        NewKind::Presentation => crate::slides::open_window(cx).detach_and_log_err(cx),
    }
}

pub(crate) fn pin_button<T: 'static>(
    shown: &RecentShown,
    cx: &Context<T>,
    refresh: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Button {
    let path = shown.path.clone();
    let selected = state::pinned(&path, cx);
    let tip = if selected {
        "取消固定"
    } else {
        "固定到顶部"
    };
    Button::new(shown.id("pin"))
        .small()
        .ghost()
        .icon(if selected {
            IconName::PinOff
        } else {
            IconName::Pin
        })
        .selected(selected)
        .tooltip(tip)
        .accessibility_label(tip)
        .on_click(cx.listener(move |this, _, _, cx| {
            state::update(cx, |state| state.toggle_pin(&path));
            refresh(this, cx);
            cx.notify();
        }))
}

/// 新建's buttons, in the same order everywhere: a blank document,
/// workbook, presentation and Markdown file. `own` is the kind of the window they are in,
/// which Ctrl+N makes; the others open in a window of their own.
pub(crate) fn new_buttons(
    cx: &App,
    own: Option<NewKind>,
    pick: impl Fn(NewKind, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    h_flex()
        .w_full()
        // The backstage also has a navigation column and can be much
        // narrower than the smallest start window.
        .when(own.is_some(), |row| row.flex_wrap())
        .gap_3()
        .children(NewKind::ALL.map(|kind| new_tile(cx, kind, own, pick.clone())))
}

/// What a 新建 button's tooltip says.
fn new_tip(cx: &App, kind: NewKind, own: Option<NewKind>) -> String {
    match own {
        Some(own) if own == kind => crate::shortcuts::tip(0, kind.label(), cx),
        None if kind == NewKind::Document => {
            crate::shortcuts::tip(0, &format!("新建{}", kind.label()), cx)
        }
        Some(_) => format!("在新窗口中新建{}", kind.label()),
        None => format!("新建{}", kind.label()),
    }
}

/// One of 新建's buttons: its kind's icon over its name.
fn new_tile(
    cx: &App,
    kind: NewKind,
    own: Option<NewKind>,
    pick: impl Fn(NewKind, &mut Window, &mut App) + 'static,
) -> Button {
    let tooltip = new_tip(cx, kind, own);
    {
        Button::new(kind.id())
            .outline()
            .accessibility_label(kind.label())
            .tooltip(tooltip)
            .h(rems(7.))
            .map(|button| match own {
                None => button.flex_1().min_w_0().px_1(),
                Some(_) => button.w(rems(10.)),
            })
            .child(
                v_flex()
                    .items_center()
                    .gap_3()
                    .child(gpui_kit::component::Icon::new(kind.icon()).size_8())
                    .child(kind.label()),
            )
            .on_click(move |_, window, cx| pick(kind, window, cx))
    }
}

/// The icon of a file's kind, by its name.
fn kind_icon(path: &Path) -> IconName {
    match FileKind::from_path(path) {
        _ if kernova_format::Format::from_path(path) == Some(kernova_format::Format::Markdown) => {
            IconName::FileCode
        }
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
            .listed()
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
pub(crate) fn modified_text(at: SystemTime) -> Option<String> {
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

/// The group a row of the list is, for its remove button to darken when
/// the pointer is over the row.
const RECENT_ROW: &str = "recent-row";

/// A short list of points, each after a round dot, in `color`: what 导出
/// says a PDF keeps, in the backstage of every kind of window.
pub(crate) fn bullet_list(points: &[&'static str], color: Hsla) -> AnyElement {
    v_flex()
        .gap_1()
        .text_color(color)
        .children(points.iter().map(|point| {
            h_flex()
                .gap_2()
                .items_center()
                .child(div().size(px(5.)).flex_shrink_0().rounded_full().bg(color))
                .child(*point)
        }))
        .into_any_element()
}

/// A file in the list: its kind's icon, its name and folder, when it was
/// changed or that it is gone, and a button that takes it out of the list.
/// The button is the grey of secondary text (`colors` is that grey and the
/// text's own colour), and as dark as the text while the pointer is over
/// the row or the row is `strong`: chosen with the keyboard.
pub(crate) fn recent_row(
    shown: &RecentShown,
    colors: (Hsla, Hsla),
    strong: bool,
    pin: Button,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (muted, ink) = colors;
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
        .group(RECENT_ROW)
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
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(BODY)
                                        .truncate()
                                        .when(missing, |name| name.text_color(muted))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .w_full()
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
        .child(pin)
        .child(
            Button::new(shown.id("remove"))
                .ghost()
                .small()
                .icon(IconName::X)
                .accessibility_label("从列表中删除")
                .tooltip("从列表中删除")
                .text_color(if strong { ink } else { muted })
                .group_hover(RECENT_ROW, move |style| style.text_color(ink))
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
        window_bounds: Some(crate::state::centered(size(px(980.), px(680.)), cx)),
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
    /// The page under the title bar, to tell whether the focus is in it.
    content_focus: FocusHandle,
    /// Each file's row of the list, to tell whether the focus is on it.
    row_focus: std::collections::HashMap<PathBuf, FocusHandle>,
    /// Set once a file or a blank one is opening: the start page closes
    /// once its window is there.
    leaving: bool,
    _subscriptions: Vec<Subscription>,
}

impl StartPage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The look follows the system from light to dark and back, unless
        // light or dark was picked in 设置.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            crate::settings::system_appearance_changed(window, cx)
        });
        let mut this = StartPage {
            recent: Vec::new(),
            focus,
            content_focus: cx.focus_handle(),
            row_focus: Default::default(),
            leaving: false,
            _subscriptions: vec![appearance],
        };
        this.refresh_recent(cx);
        this
    }

    /// Lists the files used lately at once, then when each was changed.
    fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        self.recent = RecentShown::listed(cx);
        for shown in &self.recent {
            self.row_focus
                .entry(shown.path.clone())
                .or_insert_with(|| cx.focus_handle());
        }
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
        state::update(cx, |state| state.forget(path));
        self.recent.retain(|shown| shown.path != path);
        self.row_focus.remove(path);
        cx.notify();
    }

    /// The file whose row has the focus, on its open, pin or remove button.
    fn focused_row(&self, window: &Window, cx: &App) -> Option<PathBuf> {
        self.recent
            .iter()
            .find(|shown| {
                self.row_focus
                    .get(&shown.path)
                    .is_some_and(|focus| focus.contains_focused(window, cx))
            })
            .map(|shown| shown.path.clone())
    }

    /// Moves the focus to the page's next or previous button, as Tab and
    /// Shift+Tab do, past the title bar's.
    fn step(&self, forward: bool, window: &mut Window, cx: &mut App) {
        let advance = if forward {
            Window::focus_next
        } else {
            Window::focus_prev
        };
        for _ in 0..64 {
            advance(window, cx);
            if self.content_focus.contains_focused(window, cx)
                && !self.content_focus.is_focused(window)
            {
                break;
            }
        }
    }

    /// The arrow keys go from button to button as Tab does, read as one
    /// line, as neo-ui's grids do: Up and Left back, Down and Right on,
    /// Home and End to the first (空白文档) and the last (设置). Enter opens what has the
    /// focus, and Delete takes a file out of the list.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() || self.leaving {
            return;
        }
        match event.keystroke.key.as_str() {
            "right" | "down" => self.step(true, window, cx),
            "left" | "up" => self.step(false, window, cx),
            "home" | "end" => {
                window.focus(&self.focus, cx);
                self.step(event.keystroke.key == "home", window, cx);
            }
            "delete" | "backspace" => {
                let Some(path) = self.focused_row(window, cx) else {
                    return;
                };
                let at = self.recent.iter().position(|shown| shown.path == path);
                self.forget(&path, cx);
                // The focus stays in the list: on the file after, or before.
                let next = at.and_then(|at| self.recent.get(at).or_else(|| self.recent.last()));
                match next.and_then(|shown| self.row_focus.get(&shown.path)) {
                    Some(focus) => window.focus(focus, cx),
                    None => window.focus(&self.focus, cx),
                }
            }
            "enter" => {
                // A row left with the focus by Delete; the buttons take
                // Enter themselves.
                let Some(path) = self.recent.iter().find_map(|shown| {
                    let focus = self.row_focus.get(&shown.path)?;
                    focus.is_focused(window).then(|| shown.path.clone())
                }) else {
                    return;
                };
                self.open_path(path, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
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
        let mark = crate::assets::app_icon().size_5();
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, background, foreground) = (
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.foreground,
        );
        let page = cx.entity().downgrade();
        let new = new_buttons(cx, None, {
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
                let focus = self.row_focus.get(&shown.path).cloned();
                let strong = focus
                    .as_ref()
                    .is_some_and(|focus| focus.contains_focused(window, cx));
                let row = recent_row(
                    shown,
                    (muted, foreground),
                    strong,
                    pin_button(shown, cx, |this, cx| this.refresh_recent(cx)),
                    cx.listener(move |this, _, window, cx| {
                        this.open_path(open.clone(), window, cx)
                    }),
                    cx.listener(move |this, _, _, cx| this.forget(&remove, cx)),
                );
                match focus {
                    Some(focus) => div()
                        .id(shown.id("row"))
                        .test_support()
                        .track_focus(&focus)
                        .child(row)
                        .into_any_element(),
                    None => row,
                }
            })
            .collect();
        use neo_ui::{DropdownMenu as _, MenuItem};
        let templates = Button::new("templates")
            .ghost()
            .icon(IconName::LayoutGrid)
            .label("模板中心")
            .dropdown_menu(move |menu, _, cx| {
                crate::templates::list(cx)
                    .into_iter()
                    .fold(menu, |menu, (name, template)| {
                        let page = page.clone();
                        menu.item(MenuItem::new(name).on_click(move |_, w, cx| {
                            let _ = page.update(cx, |this, cx| {
                                if !this.leaving {
                                    template.open(cx);
                                    this.leave(w, cx);
                                }
                            });
                        }))
                    })
            });
        let settings = Button::new("start-settings")
            .ghost()
            .icon(IconName::Settings)
            .label("设置")
            .tooltip("设置 (Ctrl+,)")
            .when(crate::settings::update_waiting(cx).is_some(), |button| {
                button.child(neo_ui::Tag::primary().small().child("有新版本"))
            })
            .on_click(|_, _, cx| crate::settings::open_settings(None, cx));
        let open_other = Button::new("open-other")
            .ghost()
            .icon(IconName::FolderOpen)
            .label("打开其他文件")
            .tooltip("打开其他文件 (Ctrl+O)")
            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx)));
        let heading = |text: &'static str| div().text_size(HEADING).child(text);
        // Both sections share the same edges. Let the scroll container
        // fill the viewport even when the content reaches its reading width.
        let section = || v_flex().w_full().max_w(rems(76.)).flex_shrink_0();
        let viewport = window.viewport_size();
        // Grow the margins gradually so widening the window never makes
        // the tiles narrower at a breakpoint.
        let rem = window.rem_size();
        let pad_x = ((viewport.width / rem - 24.) * 0.1).clamp(1., 2.5);
        let pad_y = ((viewport.height / rem - 18.) * 0.1).clamp(0.75, 2.);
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
            .on_key_down(cx.listener(Self::key_down))
            .on_drop(cx.listener(Self::on_drop))
            // Tab goes through the page before the title bar's buttons.
            .child(
                div()
                    .id("start-title-bar")
                    .tab_index(2)
                    .tab_group()
                    .tab_stop(false)
                    .w_full()
                    .child(self.title_bar(cx)),
            )
            .child(
                v_flex()
                    .id("start-content")
                    .test_support()
                    .track_focus(&self.content_focus)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .items_center()
                    .px(rems(pad_x))
                    .py(rems(pad_y))
                    .gap(rems(pad_y.min(1.5)))
                    .child(
                        section()
                            .gap_3()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(heading("新建"))
                                    // After the page's own buttons for Tab.
                                    .child(
                                        div()
                                            .id("start-settings-stop")
                                            .tab_index(1)
                                            .tab_group()
                                            .tab_stop(false)
                                            .child(h_flex().gap_2().child(templates).child(settings)),
                                    ),
                            )
                            .child(new),
                    )
                    .child(
                        section()
                            .gap_1()
                            .child(
                                h_flex()
                                    .pb_1()
                                    .border_b_1()
                                    .border_color(border)
                                    .justify_between()
                                    .child(heading("最近使用"))
                                    .child(open_other),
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
            )
    }
}

#[cfg(test)]
mod tests;
