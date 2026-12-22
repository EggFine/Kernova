//! 文件: Word's backstage view, over the ribbon and the document. On the
//! left, Word's commands in Word's order: 新建, 打开, then 保存, 另存为,
//! 打印, 导出 and 关闭. 打开 lists the documents used lately, which open
//! with a click, and 浏览 opens one from a folder; 打印 prints by way of a
//! PDF, 导出 creates one. The back arrow and Escape go back to the
//! document.
//!
//! As in Word, Ctrl+O opens the backstage at 打开 and Ctrl+P at 打印;
//! Ctrl+F12 opens a document from a folder at once.

use super::{
    BrowseDocument, CloseDocument, ExportPdf, NewDocument, OpenDocument, Print, SaveDocument,
    SaveDocumentAs, Workspace, confirm,
};
use crate::state;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_look::{BODY, CAPTION, HEADING, TypeScale as _};
use neo_ui::Button;
use neo_ui::ribbon::{Backstage, BackstageItem};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The backstage's pages: those of its items that are not commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackstagePage {
    New,
    Open,
    Print,
    Export,
}

impl BackstagePage {
    const ALL: [BackstagePage; 4] = [Self::New, Self::Open, Self::Print, Self::Export];

    fn id(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Open => "open",
            Self::Print => "print",
            Self::Export => "export",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.id() == id)
    }
}

/// A document in the 打开 page's list, as last looked at.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RecentShown {
    pub(super) path: PathBuf,
    /// When it was last changed, or `None` while it is being looked at.
    modified: Option<Modified>,
}

#[derive(Clone, Debug, PartialEq)]
enum Modified {
    At(String),
    /// The file is no longer there.
    Missing,
}

impl RecentShown {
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

    fn missing(&self) -> bool {
        self.modified == Some(Modified::Missing)
    }

    /// An id that stays with the document, wherever it is in the list.
    fn id(&self, part: &str) -> SharedString {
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
fn look_at(paths: Vec<PathBuf>) -> Vec<RecentShown> {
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

impl Workspace {
    /// Ctrl+O: the backstage at 打开, as Word has it.
    pub(super) fn open_document(
        &mut self,
        _: &OpenDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_backstage(BackstagePage::Open, window, cx);
    }

    /// Ctrl+P: the backstage at 打印.
    pub(super) fn show_print(&mut self, _: &Print, window: &mut Window, cx: &mut Context<Self>) {
        self.open_backstage(BackstagePage::Print, window, cx);
    }

    /// Ctrl+F12, and 浏览: a document from a folder, at once.
    pub(super) fn browse_document(
        &mut self,
        _: &BrowseDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_backstage(window, cx);
        self.confirm_discard(super::AfterSave::Open(None), window, cx);
    }

    pub(super) fn open_backstage(
        &mut self,
        page: BackstagePage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.backstage = Some(page);
        window.focus(&self.backstage_focus, cx);
        self.refresh_recent(cx);
        cx.notify();
    }

    /// Back to the document.
    pub(super) fn close_backstage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backstage.take().is_some() {
            self.focus_editor(window, cx);
            cx.notify();
        }
    }

    /// Lists the documents used lately at once, then when each was changed,
    /// once the files have been looked at.
    fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        let paths = state::current(cx).recent.paths().to_vec();
        self.recent = paths
            .iter()
            .map(|path| RecentShown {
                path: path.clone(),
                modified: None,
            })
            .collect();
        let task = cx.background_spawn(async move { look_at(paths) });
        cx.spawn(async move |this, cx| {
            let shown = task.await;
            let _ = this.update(cx, |this, cx| {
                // Only if the list is still the one looked at.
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

    /// Remembers a document just opened or saved, for the 打开 page.
    pub(super) fn remember_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        state::update(cx, |state| state.recent.add(path));
    }

    fn forget_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        state::update(cx, |state| state.recent.remove(path));
        self.recent.retain(|shown| shown.path != path);
        cx.notify();
    }

    /// A click on a document in the list: open it, or, if it is gone, say
    /// so and offer to take it out of the list, as Word does.
    fn open_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_file() {
            self.close_backstage(window, cx);
            self.open_path(path, window, cx);
            return;
        }
        if let Some(shown) = self.recent.iter_mut().find(|shown| shown.path == path) {
            shown.modified = Some(Modified::Missing);
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let question = confirm::Question {
            title: format!("找不到“{name}”"),
            detail: vec![
                format!(
                    "“{}”里没有这个文件。",
                    path.parent()
                        .map(Path::display)
                        .map(|p| p.to_string())
                        .unwrap_or_default()
                ),
                "它可能已被移动、重命名或删除。要把它从最近使用的文档中删除吗？".into(),
            ],
            choices: vec![
                confirm::Choice::primary("从列表中删除"),
                confirm::Choice::normal("保留"),
            ],
            escape: Some(1),
        };
        self.ask(question, window, cx, move |this, answer, window, cx| {
            if answer == 0 {
                this.forget_recent(&path, cx);
            }
            window.focus(&this.backstage_focus, cx);
        });
    }

    /// Runs a command from the backstage, going back to the document first.
    fn run_from_backstage(
        &mut self,
        command: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_backstage(window, cx);
        command(self, window, cx);
    }

    pub(super) fn backstage_view(
        &mut self,
        page: BackstagePage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy;
        fn command(
            cx: &mut Context<Workspace>,
            run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
        ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
            cx.listener(move |this: &mut Workspace, _: &ClickEvent, window, cx| {
                this.run_from_backstage(run, window, cx)
            })
        }
        let workspace = cx.entity().downgrade();
        let content = match page {
            BackstagePage::New => self.new_page(cx).into_any_element(),
            BackstagePage::Open => self.open_page(window, cx).into_any_element(),
            BackstagePage::Print => self.print_page(busy, cx).into_any_element(),
            BackstagePage::Export => self.export_page(busy, cx).into_any_element(),
        };
        Backstage::new("backstage")
            .focus(&self.backstage_focus)
            .item(BackstageItem::page("new", "新建").icon(IconName::FilePlus))
            .item(
                BackstageItem::page("open", "打开")
                    .icon(IconName::FolderOpen)
                    .tooltip("打开 (Ctrl+O)"),
            )
            .separator()
            .item(
                BackstageItem::command(
                    "save",
                    "保存",
                    command(cx, |this, window, cx| {
                        this.save_document(&SaveDocument, window, cx)
                    }),
                )
                .icon(IconName::Save)
                .tooltip("保存 (Ctrl+S)")
                .disabled(busy),
            )
            .item(
                BackstageItem::command(
                    "save-as",
                    "另存为",
                    command(cx, |this, window, cx| {
                        this.save_document_as(&SaveDocumentAs, window, cx)
                    }),
                )
                .icon(IconName::SaveAll)
                .tooltip("另存为 (F12)")
                .disabled(busy),
            )
            .item(
                BackstageItem::page("print", "打印")
                    .icon(IconName::Printer)
                    .tooltip("打印 (Ctrl+P)"),
            )
            .item(BackstageItem::page("export", "导出").icon(IconName::FileOutput))
            .item(
                BackstageItem::command(
                    "close",
                    "关闭",
                    command(cx, |this, window, cx| {
                        this.close_document(&CloseDocument, window, cx)
                    }),
                )
                .icon(IconName::FileX)
                .tooltip("关闭 (Ctrl+W)"),
            )
            .selected(page.id())
            .on_select(cx.listener(|this, id: &SharedString, _, cx| {
                if let Some(page) = BackstagePage::from_id(id) {
                    this.backstage = Some(page);
                    cx.notify();
                }
            }))
            .on_back(move |window, cx| {
                let _ = workspace.update(cx, |this, cx| this.close_backstage(window, cx));
            })
            .child(content)
            .into_any_element()
    }

    /// 新建: a blank document here, or a blank workbook in a window of its
    /// own.
    fn new_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_3()
            .child(
                Button::new("new-blank")
                    .outline()
                    .icon(IconName::File)
                    .label("空白文档")
                    .tooltip("空白文档 (Ctrl+N)")
                    .h(rems(7.))
                    .w(rems(10.))
                    .flex_col()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_from_backstage(
                            |this, window, cx| this.new_document(&NewDocument, window, cx),
                            window,
                            cx,
                        )
                    })),
            )
            .child(
                Button::new("new-workbook")
                    .outline()
                    .icon(IconName::FileSpreadsheet)
                    .label("空白工作簿")
                    .tooltip("在新窗口中新建空白工作簿")
                    .h(rems(7.))
                    .w(rems(10.))
                    .flex_col()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_backstage(window, cx);
                        crate::workbook::open_window(cx).detach_and_log_err(cx);
                    })),
            )
            .child(
                Button::new("new-presentation")
                    .outline()
                    .icon(IconName::Presentation)
                    .label("空白演示文稿")
                    .tooltip("在新窗口中新建空白演示文稿")
                    .h(rems(7.))
                    .w(rems(10.))
                    .flex_col()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_backstage(window, cx);
                        crate::slides::open_window(cx).detach_and_log_err(cx);
                    })),
            )
    }

    /// 打开: the documents used lately, and 浏览.
    fn open_page(&self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let rows: Vec<AnyElement> = self
            .recent
            .iter()
            .map(|shown| self.recent_row(shown, muted, cx))
            .collect();
        v_flex()
            .gap_4()
            .max_w(rems(48.))
            .child(
                Button::new("browse")
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label("浏览")
                    .tooltip("浏览 (Ctrl+F12)")
                    .w(rems(10.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.browse_document(&BrowseDocument, window, cx)
                    })),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_size(HEADING)
                            .pb_1()
                            .border_b_1()
                            .border_color(border)
                            .child("最近使用的文档"),
                    )
                    .when(rows.is_empty(), |list| {
                        list.child(
                            div()
                                .id("recent-empty")
                                .py_3()
                                .text_color(muted)
                                .child("最近没有打开过文档。点“浏览”从文件夹里打开一个。")
                                .test_support(),
                        )
                    })
                    .children(rows),
            )
    }

    fn recent_row(&self, shown: &RecentShown, muted: Hsla, cx: &mut Context<Self>) -> AnyElement {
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
        let open = {
            let path = shown.path.clone();
            cx.listener(move |this, _, window, cx| this.open_recent(path.clone(), window, cx))
        };
        let remove = {
            let path = shown.path.clone();
            cx.listener(move |this, _, _, cx| this.forget_recent(&path, cx))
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
                        IconName::FileText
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

    /// 打印: by way of a PDF, in the system's PDF viewer.
    fn print_page(&self, busy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_4()
            .max_w(rems(36.))
            .items_start()
            .child(
                Button::new("print-now")
                    .primary()
                    .icon(IconName::Printer)
                    .label("打印")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_from_backstage(|this, window, cx| this.print(window, cx), window, cx)
                    })),
            )
            .child(div().text_color(muted).child(
                "Kernova 先把文档生成 PDF，再用系统的 PDF 阅读器打开。在阅读器的打印对话框里选择打印机、份数和页码范围。",
            ))
    }

    /// 导出: a PDF of the document.
    fn export_page(&self, busy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_4()
            .max_w(rems(36.))
            .items_start()
            .child(div().text_size(HEADING).child("创建 PDF 文档"))
            .child(
                v_flex()
                    .gap_1()
                    .text_color(muted)
                    .child("· 保留版式、字体和图片")
                    .child("· 内容不容易被改动")
                    .child("· 在任何设备上看起来都一样"),
            )
            .child(
                Button::new("export-pdf")
                    .primary()
                    .icon(IconName::FileOutput)
                    .label("创建 PDF")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_from_backstage(
                            |this, window, cx| this.export_pdf(&ExportPdf, window, cx),
                            window,
                            cx,
                        )
                    })),
            )
    }
}
