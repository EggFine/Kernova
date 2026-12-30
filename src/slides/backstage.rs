//! 文件: PowerPoint's backstage view, over the ribbon and the slides. So
//! far its 新建 (a blank presentation, document or workbook, each in a
//! window of its own), 打开 (the files used lately, and 浏览), 保存, 另存为,
//! 打印 and 导出 (in `print`) and 关闭. As in PowerPoint, Ctrl+O opens it at
//! 打开 and Ctrl+P at 打印, and the back arrow and Escape go back to the
//! slides.

use super::{
    ClosePresentation, OpenFile, PresentationWindow, SavePresentation, SavePresentationAs,
};
use crate::start::{NewKind, RecentShown};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_look::HEADING;
use neo_ui::Button;
use neo_ui::ribbon::{Backstage, BackstageItem};
use std::path::PathBuf;

actions!(kernova_presentation, [BrowsePresentation]);

/// The backstage's pages: those of its items that are not commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackstagePage {
    New,
    Open,
    Print,
    Export,
}

impl BackstagePage {
    fn id(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Open => "open",
            Self::Print => "print",
            Self::Export => "export",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        [Self::New, Self::Open, Self::Print, Self::Export]
            .into_iter()
            .find(|page| page.id() == id)
    }
}

impl PresentationWindow {
    /// Ctrl+O: the backstage at 打开.
    pub(super) fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        self.open_backstage(BackstagePage::Open, window, cx);
    }

    pub(super) fn open_backstage(
        &mut self,
        page: BackstagePage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.context_menu = None;
        self.backstage = Some(page);
        window.focus(&self.backstage_focus, cx);
        self.refresh_recent(cx);
        cx.notify();
    }

    /// Back to the slides.
    pub(super) fn close_backstage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backstage.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        self.recent = RecentShown::listed(cx);
        let paths: Vec<PathBuf> = self.recent.iter().map(|shown| shown.path.clone()).collect();
        let task = cx.background_spawn(async move { crate::start::look_at(paths) });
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

    /// 浏览 (Ctrl+F12): a file from a folder, in a window of its kind.
    pub(super) fn browse_presentation(
        &mut self,
        _: &BrowsePresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_backstage(window, cx);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("打开".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = cx.update(|_, cx| crate::workbook::open_file(path, cx));
            }
        })
        .detach();
    }

    /// A file in the list: opened in a window of its kind, or shown as gone.
    fn open_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !path.is_file() {
            if let Some(shown) = self.recent.iter_mut().find(|shown| shown.path == path) {
                shown.modified = Some(crate::start::Modified::Missing);
            }
            cx.notify();
            return;
        }
        self.close_backstage(window, cx);
        crate::workbook::open_file(path, cx);
    }

    fn forget_recent(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        crate::state::update(cx, |state| state.forget(path));
        self.recent.retain(|shown| shown.path != path);
        cx.notify();
    }

    fn run_from_backstage(
        &mut self,
        command: fn(&mut PresentationWindow, &mut Window, &mut Context<PresentationWindow>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_backstage(window, cx);
        command(self, window, cx);
    }

    pub(super) fn backstage_view(
        &mut self,
        page: BackstagePage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        fn command(
            cx: &mut Context<PresentationWindow>,
            run: fn(&mut PresentationWindow, &mut Window, &mut Context<PresentationWindow>),
        ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
            cx.listener(
                move |this: &mut PresentationWindow, _: &ClickEvent, window, cx| {
                    this.run_from_backstage(run, window, cx)
                },
            )
        }
        let busy = self.busy;
        let shown = cx.entity().downgrade();
        let content = match page {
            BackstagePage::New => self.new_page(cx),
            BackstagePage::Open => self.open_page(cx),
            BackstagePage::Print => self.print_page(window, cx),
            BackstagePage::Export => self.export_page(window, cx),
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
                        this.save_presentation(&SavePresentation, window, cx)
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
                        this.save_presentation_as(&SavePresentationAs, window, cx)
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
                        crate::preflight::slides(&this.presentation).show(
                            "PowerPoint 文件交换检查",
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
                        this.close_presentation(&ClosePresentation, window, cx)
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
                let _ = shown.update(cx, |this, cx| this.close_backstage(window, cx));
            })
            .child(content)
            .into_any_element()
    }

    /// 新建: a blank presentation, document or workbook, each in a window of
    /// its own.
    fn new_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown = cx.entity().downgrade();
        crate::start::new_buttons(cx, Some(NewKind::Presentation), move |kind, window, cx| {
            let _ = shown.update(cx, |this, cx| this.close_backstage(window, cx));
            crate::start::open_new(kind, cx);
        })
        .into_any_element()
    }

    /// 打开: 浏览, and the files used lately.
    fn open_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, ink, border) = (theme.muted_foreground, theme.foreground, theme.border);
        let rows: Vec<AnyElement> = self
            .recent
            .iter()
            .map(|shown| {
                let (open, remove) = (shown.path.clone(), shown.path.clone());
                crate::start::recent_row(
                    shown,
                    (muted, ink),
                    false,
                    crate::start::pin_button(shown, cx, |this, cx| this.refresh_recent(cx)),
                    cx.listener(move |this, _, window, cx| {
                        this.open_recent(open.clone(), window, cx)
                    }),
                    cx.listener(move |this, _, _, cx| this.forget_recent(&remove, cx)),
                )
            })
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
                        this.browse_presentation(&BrowsePresentation, window, cx)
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
                            .child("最近使用的文件"),
                    )
                    .when(rows.is_empty(), |list| {
                        list.child(
                            div()
                                .id("recent-empty")
                                .py_3()
                                .text_color(muted)
                                .child("最近没有打开过文件。点“浏览”从文件夹里打开一个。")
                                .test_support(),
                        )
                    })
                    .children(rows),
            )
            .into_any_element()
    }
}
