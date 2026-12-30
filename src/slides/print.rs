//! 文件's 打印 (Ctrl+P) and 导出, as PowerPoint has them: which slides
//! (全部, 所选, 当前 or a range such as 1,3,5-8), whether hidden ones go
//! too, and how each page holds them: 整页幻灯片, 备注页 or 讲义 of 1, 2,
//! 3, 4, 6 or 9 slides, on the paper chosen, upright or across. 打印 shows
//! the pages beside the settings and writes them as a PDF that the system's
//! PDF viewer opens, whose print dialog picks the printer; 导出 writes the
//! PDF where the person says.

use super::PresentationWindow;
use super::backstage::BackstagePage;
use crate::workspace;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::slide_view::paint_print_page;
use kernova_editor::slides_print::{
    HANDOUTS, PrintLayout, PrintPage, PrintSettings, parse_slide_range, print_pages,
};
use kernova_sheet::Paper;
use neo_look::HEADING;
use neo_ui::{Button, Checkbox, Input, Segmented, Select, SelectOption, Toast};
use std::path::{Path, PathBuf};
use std::rc::Rc;

actions!(kernova_presentation, [PrintPresentation]);

/// Which slides 打印 and 导出 take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PrintRange {
    #[default]
    All,
    Selected,
    Current,
    Custom,
}

const RANGES: [(PrintRange, &str); 4] = [
    (PrintRange::All, "全部幻灯片"),
    (PrintRange::Selected, "所选幻灯片"),
    (PrintRange::Current, "当前幻灯片"),
    (PrintRange::Custom, "自定义范围"),
];

/// The layouts 打印 offers, by their names in PowerPoint's list.
pub(super) fn layouts() -> Vec<(PrintLayout, String)> {
    let mut all = vec![
        (PrintLayout::Slides, "整页幻灯片".to_owned()),
        (PrintLayout::Notes, "备注页".to_owned()),
    ];
    all.extend(HANDOUTS.iter().map(|per_page| {
        let name = if *per_page == 3 {
            "讲义：每页 3 张幻灯片，旁边有横线".to_owned()
        } else {
            format!("讲义：每页 {per_page} 张幻灯片")
        };
        (PrintLayout::Handouts(*per_page), name)
    }));
    all
}

/// What 打印 and 导出 take, and which page the preview shows.
pub(super) struct PrintState {
    pub(super) range: PrintRange,
    /// 自定义范围's slides, as typed.
    pub(super) custom: Entity<InputState>,
    /// 打印隐藏幻灯片.
    pub(super) hidden: bool,
    pub(super) layout: usize,
    /// 幻灯片加框, for full slides.
    pub(super) frame: bool,
    pub(super) landscape: bool,
    pub(super) paper: usize,
    pub(super) preview: usize,
    layout_options: Rc<[SelectOption<usize>]>,
    paper_options: Rc<[SelectOption<usize>]>,
}

impl PrintState {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        PrintState {
            range: PrintRange::default(),
            custom: cx.new(|cx| InputState::new(window, cx).placeholder("例如 1,3,5-8")),
            hidden: false,
            layout: 0,
            frame: false,
            landscape: false,
            paper: 0,
            preview: 0,
            layout_options: layouts()
                .into_iter()
                .enumerate()
                .map(|(at, (_, name))| SelectOption::new(at, name))
                .collect(),
            paper_options: Paper::ALL
                .iter()
                .enumerate()
                .map(|(at, paper)| SelectOption::new(at, paper.label()))
                .collect(),
        }
    }
}

impl PresentationWindow {
    /// Ctrl+P: the backstage at 打印.
    pub(super) fn print_presentation(
        &mut self,
        _: &PrintPresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_backstage(BackstagePage::Print, window, cx);
    }

    /// What the 打印 page's choices print, or why they print nothing.
    pub(super) fn print_settings(&self, cx: &App) -> Result<PrintSettings, PrintProblem> {
        let slides = self.presentation.slides();
        let count = slides.len();
        let chosen: Vec<usize> = match self.print.range {
            PrintRange::All => (0..count).collect(),
            PrintRange::Selected => {
                let chosen = self.chosen_slides(cx);
                (0..count)
                    .filter(|index| chosen.contains(&slides[*index].id))
                    .collect()
            }
            PrintRange::Current => (self.current < count)
                .then_some(self.current)
                .into_iter()
                .collect(),
            PrintRange::Custom => {
                let typed = self.print.custom.read(cx).value();
                parse_slide_range(&typed, count).ok_or(PrintProblem::BadRange(count))?
            }
        };
        let chosen: Vec<usize> = chosen
            .into_iter()
            .filter(|index| self.print.hidden || !slides[*index].hidden)
            .collect();
        if chosen.is_empty() {
            return Err(if count == 0 {
                PrintProblem::NoSlides
            } else {
                PrintProblem::AllHidden
            });
        }
        let layout = layouts()
            .get(self.print.layout)
            .map_or(PrintLayout::Slides, |(layout, _)| *layout);
        Ok(PrintSettings {
            slides: chosen,
            layout,
            frame: self.print.frame,
            paper: Paper::ALL
                .get(self.print.paper)
                .copied()
                .unwrap_or_default()
                .points(),
            landscape: self.print.landscape,
        })
    }

    /// The pages the choices print.
    pub(super) fn print_preview_pages(&self, cx: &App) -> Result<Vec<PrintPage>, PrintProblem> {
        Ok(print_pages(&self.presentation, &self.print_settings(cx)?))
    }

    /// The file's name without its extension, for the PDF's.
    fn pdf_stem(&self) -> String {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名演示文稿".to_owned())
    }

    /// 打印: a PDF in the temporary folder, opened in the system's PDF
    /// viewer, whose print dialog picks the printer.
    pub(super) fn print_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = match crate::output::print_path(&self.pdf_stem()) {
            Ok(path) => path,
            Err(e) => {
                self.notify(Toast::error(format!("无法创建打印文件。{e}")), window, cx);
                return;
            }
        };
        self.write_pdf(path, true, window, cx);
    }

    /// 导出: a PDF where the person says.
    pub(super) fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(problem) = self.print_settings(cx) {
            self.notify(
                Toast::error(problem.text(Purpose::Export)).title("无法导出"),
                window,
                cx,
            );
            return;
        }
        let directory = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(workspace::default_directory);
        let name = format!("{}.pdf", self.pdf_stem());
        let path = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let suffix = crate::output::pdf_suffix(&path);
            let _ = this.update_in(cx, |this, window, cx| {
                crate::output::destination(
                    this,
                    path,
                    suffix,
                    window,
                    cx,
                    move |this, path, window, cx| this.write_pdf(path, false, window, cx),
                )
            });
        })
        .detach();
    }

    /// Lays the PDF out here, writes it in the background, and says how it
    /// went; `open` opens it once written. The backstage goes once it is
    /// written.
    pub(super) fn write_pdf(
        &mut self,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let purpose = if open {
            Purpose::Print
        } else {
            Purpose::Export
        };
        let written = self
            .print_settings(cx)
            .map_err(|problem| problem.text(purpose))
            .and_then(|settings| {
                kernova_editor::slides_pdf::export_print_pdf(
                    &self.presentation,
                    &settings,
                    &self.fonts,
                    window.text_system(),
                )
                .map_err(|error| error.to_string())
            });
        let pdf = match written {
            Ok(pdf) => pdf,
            Err(error) => {
                let title = if open { "无法打印" } else { "无法导出" };
                self.notify(Toast::error(error).title(title), window, cx);
                return;
            }
        };
        self.close_backstage(window, cx);
        let pages = pdf.pages;
        let task = cx.background_spawn({
            let path = path.clone();
            async move {
                if let Some(directory) = path.parent() {
                    std::fs::create_dir_all(directory)?;
                }
                kernova_format::save_pdf(&path, pdf.bytes)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let toast = match result {
                    Ok(()) if open => {
                        cx.open_with_system(&path);
                        Toast::info(format!(
                            "共 {pages} 页，已在 PDF 阅读器中打开，请在那里选择打印机并打印。"
                        ))
                    }
                    Ok(()) => Toast::success(format!("已导出“{name}”，共 {pages} 页。")),
                    Err(error) => Toast::error(format!("无法写入“{name}”：{error}")),
                };
                this.notify(toast, window, cx);
            });
        })
        .detach();
    }

    /// The settings 打印 and 导出 share, in groups with a heading each, in
    /// the words of the page they are on.
    fn print_choices(&self, purpose: Purpose, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let range = RANGES
            .iter()
            .position(|(range, _)| *range == self.print.range)
            .unwrap_or(0);
        let layout = layouts()
            .get(self.print.layout)
            .map_or(PrintLayout::Slides, |(layout, _)| *layout);
        let any_hidden = self.presentation.slides().iter().any(|slide| slide.hidden);
        let problem = self.print_settings(cx).err();
        let (which, hidden, per_page) = match purpose {
            Purpose::Print => ("打印哪些幻灯片", "打印隐藏幻灯片", "每页打印什么"),
            Purpose::Export => ("导出哪些幻灯片", "包含隐藏幻灯片", "每页放什么"),
        };
        let field = |element: AnyElement| div().w(rems(18.)).child(element);
        let slides = settings_group(which, muted)
            .child(
                RANGES
                    .iter()
                    .fold(
                        Segmented::new("print-range").small().trough(),
                        |choices, (_, label)| choices.child(*label),
                    )
                    .selected_index(range)
                    .on_click(cx.listener(|this, at: &usize, window, cx| {
                        this.print.range = RANGES[*at].0;
                        this.print.preview = 0;
                        if this.print.range == PrintRange::Custom {
                            let custom = this.print.custom.clone();
                            custom.update(cx, |input, cx| input.focus(window, cx));
                        }
                        cx.notify();
                    })),
            )
            .when(self.print.range == PrintRange::Custom, |group| {
                group.child(field(
                    Input::new(&self.print.custom)
                        .accessibility_label("幻灯片编号")
                        .into_any_element(),
                ))
            })
            .child(
                Checkbox::new("print-hidden")
                    .label(hidden)
                    .checked(self.print.hidden && any_hidden)
                    .disabled(!any_hidden)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.print.hidden = *on;
                        this.print.preview = 0;
                        cx.notify();
                    })),
            )
            .when_some(problem, |group, problem| {
                group.child(
                    div()
                        .id("print-error")
                        .text_sm()
                        .text_color(danger)
                        .child(problem.text(purpose))
                        .test_support(),
                )
            });
        let pages = settings_group(per_page, muted)
            .child(field(
                Select::new("print-layout", self.print.layout_options.clone())
                    .selected(Some(self.print.layout))
                    .accessibility_label(per_page)
                    .on_change(cx.listener(|this, at: &usize, _, cx| {
                        this.print.layout = *at;
                        this.print.preview = 0;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .when(layout == PrintLayout::Slides, |group| {
                group
                    .child(
                        Checkbox::new("print-frame")
                            .label("幻灯片加框")
                            .checked(self.print.frame)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.print.frame = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("每张幻灯片一页，页面和幻灯片一样大。"),
                    )
            });
        let paper_groups = (layout != PrintLayout::Slides).then(|| {
            [
                settings_group("方向", muted)
                    .child(
                        Segmented::new("print-orientation")
                            .joined()
                            .child("纵向")
                            .child("横向")
                            .selected_index(usize::from(self.print.landscape))
                            .on_click(cx.listener(|this, at: &usize, _, cx| {
                                this.print.landscape = *at == 1;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
                settings_group("纸张", muted)
                    .child(field(
                        Select::new("print-paper", self.print.paper_options.clone())
                            .selected(Some(self.print.paper))
                            .accessibility_label("纸张")
                            .on_change(cx.listener(|this, at: &usize, _, cx| {
                                this.print.paper = *at;
                                cx.notify();
                            }))
                            .into_any_element(),
                    ))
                    .into_any_element(),
            ]
        });
        v_flex()
            .gap_5()
            .items_start()
            .child(div().text_size(HEADING).child("设置"))
            .child(slides)
            .child(pages)
            .children(paper_groups.into_iter().flatten())
            .into_any_element()
    }

    /// The page the preview shows, the paper on a grey ground, and the
    /// arrows that page through the rest.
    fn print_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (ground, border, muted) = (theme.muted, theme.border, theme.muted_foreground);
        let pages = self.print_preview_pages(cx).unwrap_or_default();
        let count = pages.len();
        let at = self.print.preview.min(count.saturating_sub(1));
        let page = pages.into_iter().nth(at);
        let (presentation, fonts, pictures) = (
            self.presentation.clone(),
            self.fonts.clone(),
            self.pictures.clone(),
        );
        let sheet = page.map(|page| {
            let shape = page.size;
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let room = Bounds::new(
                        bounds.origin + point(px(16.), px(16.)),
                        size(bounds.size.width - px(32.), bounds.size.height - px(32.)),
                    );
                    let paper = super::show::fitted(room, shape);
                    window.paint_quad(fill(paper.dilate(px(1.)), border));
                    paint_print_page(&presentation, &page, paper, &fonts, &pictures, window, cx);
                },
            )
            .size_full()
        });
        let place = if count == 0 {
            "没有要打印的页".to_owned()
        } else {
            format!("第 {} 页，共 {count} 页", at + 1)
        };
        v_flex()
            .id("print-preview")
            .test_support()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .bg(ground)
            .rounded_md()
            .child(div().flex_1().min_h_0().children(sheet))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .py_2()
                    .text_sm()
                    .text_color(muted)
                    .child(
                        Button::new("print-preview-previous")
                            .ghost()
                            .small()
                            .icon(IconName::ChevronLeft)
                            .accessibility_label("上一页")
                            .disabled(at == 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.print.preview = this.print.preview.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(div().id("print-preview-place").child(place).test_support())
                    .child(
                        Button::new("print-preview-next")
                            .ghost()
                            .small()
                            .icon(IconName::ChevronRight)
                            .accessibility_label("下一页")
                            .disabled(at + 1 >= count)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.print.preview = (at + 1).min(count.saturating_sub(1));
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    /// A backstage page of 打印 or 导出: its column on the left, the pages
    /// the settings make on the right.
    fn with_preview(
        &self,
        column: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let area = window.viewport_size();
        let preview = h_flex().min_w_0().child(self.print_preview(cx));
        if area.width < (window.rem_size() * 62.).max(px(1060.)) {
            v_flex()
                .w_full()
                .gap_4()
                .items_stretch()
                .child(
                    preview
                        .w_full()
                        .flex_none()
                        .h((area.height * 0.43).clamp(px(245.), px(420.))),
                )
                .child(column)
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(div().w(rems(26.)).flex_none().child(column))
                .child(
                    preview
                        .flex_1()
                        .h((area.height - px(224.)).clamp(px(360.), px(980.))),
                )
                .into_any_element()
        }
    }

    /// 打印: the button, the settings, and the pages they print.
    pub(super) fn print_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let ready = self.print_settings(cx).is_ok();
        let column = v_flex()
            .gap_5()
            .items_start()
            .child(
                Button::new("print-now")
                    .primary()
                    .icon(IconName::Printer)
                    .label("打印")
                    .tooltip("打印 (Ctrl+P)")
                    .disabled(self.busy || !ready)
                    .on_click(cx.listener(|this, _, window, cx| this.print_now(window, cx))),
            )
            .child(self.print_choices(Purpose::Print, cx))
            .child(div().text_sm().text_color(muted).child(
                "Kernova 先把这些页生成 PDF，再用系统的 PDF 阅读器打开。在阅读器的打印对话框里选择打印机和份数。",
            ))
            .into_any_element();
        self.with_preview(column, window, cx)
    }

    /// 导出: a PDF, with the same settings and preview as 打印.
    pub(super) fn export_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let ready = self.print_settings(cx).is_ok();
        let column = v_flex()
            .gap_5()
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
            .child(self.print_choices(Purpose::Export, cx))
            .child(
                Button::new("export-pdf")
                    .primary()
                    .icon(IconName::FileOutput)
                    .label("创建 PDF")
                    .disabled(self.busy || !ready)
                    .on_click(cx.listener(|this, _, window, cx| this.export_pdf(window, cx))),
            )
            .into_any_element();
        self.with_preview(column, window, cx)
    }
}

/// Whether the settings are for 打印 or for 导出, which word them each in
/// their own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Print,
    Export,
}

/// Why the choices make no pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PrintProblem {
    NoSlides,
    /// Every slide chosen is hidden, and hidden ones are left out.
    AllHidden,
    /// 自定义范围's numbers aren't slides: there are this many.
    BadRange(usize),
}

impl PrintProblem {
    pub(super) fn text(self, purpose: Purpose) -> String {
        let (verb, hidden) = match purpose {
            Purpose::Print => ("打印", "打印隐藏幻灯片"),
            Purpose::Export => ("导出", "包含隐藏幻灯片"),
        };
        match self {
            PrintProblem::NoSlides => "演示文稿里还没有幻灯片。".to_owned(),
            PrintProblem::AllHidden => {
                format!("选中的幻灯片都已隐藏。勾选“{hidden}”可以把它们也{verb}出来。")
            }
            PrintProblem::BadRange(count) => {
                format!("请填写要{verb}的幻灯片编号，在 1 到 {count} 之间，例如 1,3,5-8。")
            }
        }
    }
}

/// A group of settings: its heading in small grey words over its controls.
fn settings_group(heading: &'static str, muted: Hsla) -> Div {
    v_flex()
        .gap_2()
        .items_start()
        .child(div().text_sm().text_color(muted).child(heading))
}

pub(super) fn bind_keys(cx: &mut App, key: impl Fn(&'static str, &'static str) -> &'static str) {
    cx.bind_keys([KeyBinding::new(
        key("cmd-p", "ctrl-p"),
        PrintPresentation,
        Some(super::CONTEXT),
    )]);
}
