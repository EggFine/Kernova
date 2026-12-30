//! 文件: Word's backstage view, over the ribbon and the document. On the
//! left, Word's commands in Word's order: 新建, 打开, then 保存, 另存为,
//! 打印, 导出 and 关闭. 打开 lists the documents used lately, which open
//! with a click, and 浏览 opens one from a folder; 打印 prints by way of a
//! PDF, 导出 creates one. The back arrow and Escape go back to the
//! document.
//!
//! As in Word, Ctrl+O opens the backstage at 打开 and Ctrl+P at 打印;
//! Ctrl+F12 opens a document from a folder at once.

use super::export::printed_markup;
use super::{
    BrowseDocument, CloseDocument, NewDocument, OpenDocument, Print, SaveDocument, SaveDocumentAs,
    Workspace, confirm,
};
use crate::start::NewKind;
use crate::state;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::TrackedKind;
use kernova_editor::layout::Markup;
use kernova_mcp::tools::PdfMarks;
use neo_look::HEADING;
use neo_ui::ribbon::{Backstage, BackstageItem};
use neo_ui::{Button, Checkbox};
use std::path::{Path, PathBuf};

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

pub(super) use crate::start::RecentShown;
use crate::start::{Modified, look_at};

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
        self.change_card.update(cx, |card, cx| card.hold(false, cx));
        self.project_markdown(cx);
        self.backstage = Some(page);
        self.pdf_marks = PdfMarks::default();
        window.focus(&self.backstage_focus, cx);
        self.refresh_recent(cx);
        cx.notify();
    }

    /// Back to the document.
    pub(super) fn close_backstage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.print_preview.update(cx, |view, _| view.reset());
        if self.backstage.take().is_some() {
            self.focus_editor(window, cx);
            cx.notify();
        }
    }

    /// Lists the documents used lately at once, then when each was changed,
    /// once the files have been looked at.
    fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        self.recent = RecentShown::listed(cx);
        let paths: Vec<PathBuf> = self.recent.iter().map(|shown| shown.path.clone()).collect();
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
        if !kernova_text::sensitive(path) {
            state::update(cx, |state| state.recent.add(path));
        }
    }

    fn forget_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        state::update(cx, |state| state.forget(path));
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
        command: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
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
            BackstagePage::Print => {
                let marks = self.pdf_marks;
                let key = format!(
                    "{:?} {:?} {:?}",
                    self.editor.read(cx).revision(),
                    marks.comments,
                    marks.changes
                );
                crate::preview::Preview::start(
                    &self.print_preview,
                    key,
                    window,
                    cx,
                    move |this, w, cx| crate::file_window::FileWindow::pdf_with(this, marks, w, cx),
                );
                crate::preview::with_settings(
                    self.print_page(busy, cx).into_any_element(),
                    &self.print_preview,
                    window,
                )
            }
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
                .tooltip(crate::shortcuts::tip(1, "保存", cx))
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
                .tooltip(crate::shortcuts::tip(2, "另存为", cx))
                .disabled(busy),
            )
            .item(
                BackstageItem::command(
                    "history",
                    "版本历史",
                    command(cx, |this, window, cx| {
                        if let Some(file) = &this.file {
                            crate::versions::show(file.path.clone(), window, cx);
                        }
                    }),
                )
                .icon(IconName::BookOpen)
                .disabled(busy || self.file.is_none()),
            )
            .item(
                BackstageItem::command(
                    "preflight",
                    "兼容性检查",
                    command(cx, |this, window, cx| {
                        let doc = this.editor.read(cx).document();
                        let mut report = crate::preflight::word(doc, kernova_format::Format::Docx);
                        report.include(
                            "DOC",
                            crate::preflight::word(doc, kernova_format::Format::Doc),
                        );
                        report.show(
                            "Word 文件交换检查",
                            this.file.as_ref().map(|f| f.dropped.as_slice()),
                            window,
                            cx,
                        );
                    }),
                )
                .icon(IconName::FileText)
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
            .separator()
            .item(
                BackstageItem::command(
                    "settings",
                    crate::settings::entry_label(cx),
                    command(cx, |_, _, cx| crate::settings::open_settings(None, cx)),
                )
                .icon(IconName::Settings)
                .tooltip("设置 (Ctrl+,)"),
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

    /// 新建: a blank document here, or a blank workbook or presentation in
    /// a window of its own.
    fn new_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.entity().downgrade();
        let own = if self.markdown.is_some() {
            NewKind::Markdown
        } else {
            NewKind::Document
        };
        crate::start::new_buttons(cx, Some(own), move |kind, window, cx| {
            let _ = workspace.update(cx, |this, cx| match kind {
                NewKind::Document if this.markdown.is_none() => this.run_from_backstage(
                    |this, window, cx| this.new_document(&NewDocument, window, cx),
                    window,
                    cx,
                ),
                other => {
                    this.close_backstage(window, cx);
                    crate::start::open_new(other, cx);
                }
            });
        })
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
        let (open, remove) = (shown.path.clone(), shown.path.clone());
        crate::start::recent_row(
            shown,
            (muted, cx.theme().foreground),
            false,
            crate::start::pin_button(shown, cx, |this, cx| this.refresh_recent(cx)),
            cx.listener(move |this, _, window, cx| this.open_recent(open.clone(), window, cx)),
            cx.listener(move |this, _, _, cx| this.forget_recent(&remove, cx)),
        )
    }

    /// Whether the PDF shows the comments and the tracked changes, if there
    /// are any: as the window does unless it is said here.
    fn marks_choice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let editor = self.editor.read(cx);
        let has_comments = !editor.document().comments().is_empty();
        let has_changes = !editor.tracked_changes().is_empty();
        if !has_comments && !has_changes {
            return None;
        }
        let markup = printed_markup(self.pdf_marks, editor.markup());
        let shows_comments = self.pdf_marks.comments.unwrap_or(editor.shows_comments());
        let is_formatting = |kind| {
            matches!(
                kind,
                TrackedKind::Formatted | TrackedKind::ParagraphFormatted
            )
        };
        let changes = editor.tracked_changes();
        let notes = editor.shows_formatting_changes()
            && changes.iter().any(|change| is_formatting(change.kind));
        let muted = cx.theme().muted_foreground;
        let choice = |choice: Checkbox, told: &'static str| {
            let told = div().pl(rems(1.5)).text_sm().text_color(muted).child(told);
            v_flex().gap_1().child(choice).child(told)
        };
        let comments = has_comments.then(|| {
            let with_them = Checkbox::new("pdf-comments")
                .label("带上批注")
                .checked(shows_comments)
                .on_click(cx.listener(|this, shown: &bool, _, cx| {
                    this.pdf_marks.comments = Some(*shown);
                    cx.notify();
                }));
            choice(with_them, "页面会缩小一些，批注排在每页的右边。")
        });
        let changes = has_changes.then(|| {
            let with_them = Checkbox::new("pdf-changes")
                .label("带上修订标记")
                .checked(markup.shows_bars())
                .on_click(cx.listener(|this, shown: &bool, _, cx| {
                    this.pdf_marks.changes = Some(*shown);
                    cx.notify();
                }));
            choice(
                with_them,
                match markup {
                    Markup::All if notes => {
                        "插入和删除的文字都标出来，改过的行旁边有竖线，格式的更改写在页面右边。"
                    }
                    Markup::All => "插入和删除的文字都标出来，改过的行旁边有竖线。",
                    Markup::Simple => "文字是改完的样子，改过的行旁边有竖线。",
                    Markup::None => "文档里还有没处理的修订，导出的是改完的样子，看不出改过哪里。",
                    Markup::Original => "文档里还有没处理的修订，导出的是改动之前的样子。",
                },
            )
        });
        Some(v_flex().gap_3().children(comments).children(changes))
    }

    /// 打印: by way of a PDF, in the system's PDF viewer.
    fn print_page(&self, busy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_4()
            .max_w(rems(36.))
            .items_start()
            .children(self.marks_choice(cx))
            .child(
                Button::new("print-now")
                    .primary()
                    .icon(IconName::Printer)
                    .label("打印")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let marks = this.pdf_marks;
                        this.run_from_backstage(
                            |this, window, cx| this.print(marks, window, cx),
                            window,
                            cx,
                        )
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
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_size(HEADING).child("创建 PDF 文档"))
                    .child(crate::start::bullet_list(
                        &[
                            "保留版式、字体和图片",
                            "内容不容易被改动",
                            "在任何设备上看起来都一样",
                        ],
                        muted,
                    )),
            )
            .children(self.marks_choice(cx))
            .child(
                Button::new("export-pdf")
                    .primary()
                    .icon(IconName::FileOutput)
                    .label("创建 PDF")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let marks = this.pdf_marks;
                        this.run_from_backstage(
                            |this, window, cx| this.export_pdf_with(marks, window, cx),
                            window,
                            cx,
                        )
                    })),
            )
            .child(div().text_size(HEADING).child("从大纲创建演示文稿"))
            .child(div().text_color(muted).child("按标题分节，正文提炼为要点，原段落放进演讲者备注。图片单独成页。采用接受修订后的内容，原文保持不变。"))
            .child(Button::new("outline-slides").icon(IconName::FileOutput)
                .label("创建演示文稿").disabled(busy)
                .on_click(cx.listener(|this,_,window,cx|{
                    this.run_from_backstage(Self::outline_slides,window,cx)
                })))
    }
}
