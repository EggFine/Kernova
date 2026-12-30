//! 文件, Excel's backstage: 新建, 打开, 保存, 另存为, 打印, 导出 and 关闭;
//! and 页面布局's page setup: 纸张方向, 纸张大小, 打印区域, 调整为合适大小 and
//! printing the gridlines. 打印 and 导出 write the PDF that the sheets'
//! page setups lay out; 打印 opens it in the system's PDF viewer, whose
//! print dialog picks the printer.

use super::grid::to_cell_range;
use super::{CloseWorkbook, OpenFile, SaveWorkbook, SaveWorkbookAs, WorkbookWindow};
use crate::workspace;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::fonts::FontBook;
use kernova_editor::sheet_pdf::{PrintOptions, PrintWhat, export_workbook_pdf_with};
use kernova_sheet::{CellRange, PageScale, PageSetup, Paper};
use neo_look::HEADING;
use neo_ui::ribbon::{Backstage, BackstageItem, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{
    Button, Checkbox, DropdownMenu as _, MenuItem, Segmented, Select, SelectOption, SelectSize,
    Toast,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;

actions!(kernova_workbook_print, [PrintWorkbook, OpenBackstage]);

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

/// What 打印 and 导出 take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PrintChoice {
    #[default]
    ActiveSheet,
    Workbook,
    Selection,
}

const CHOICES: [(PrintChoice, &str); 3] = [
    (PrintChoice::ActiveSheet, "打印活动工作表"),
    (PrintChoice::Workbook, "打印整个工作簿"),
    (PrintChoice::Selection, "打印选定区域"),
];

/// 调整为合适大小's four, as Excel's 打印 page offers them.
const FITS: [(PageScale, &str); 4] = [
    (PageScale::Percent(100), "无缩放"),
    (PageScale::FitTo { wide: 1, tall: 1 }, "将工作表调整为一页"),
    (PageScale::FitTo { wide: 1, tall: 0 }, "将所有列调整为一页"),
    (PageScale::FitTo { wide: 0, tall: 1 }, "将所有行调整为一页"),
];

/// 缩放比例's list.
const PERCENTS: [u16; 18] = [
    10, 25, 50, 75, 85, 90, 95, 100, 105, 110, 115, 125, 150, 175, 200, 250, 300, 400,
];

/// The backstage, and what 打印 prints.
pub(super) struct PrintState {
    pub(super) backstage: Option<BackstagePage>,
    pub(super) focus: FocusHandle,
    pub(super) choice: PrintChoice,
    pub(super) ignore_print_area: bool,
    paper_options: Rc<[SelectOption<usize>]>,
    pages_options: Rc<[SelectOption<u32>]>,
    percent_options: Rc<[SelectOption<u16>]>,
}

impl PrintState {
    pub(super) fn new(cx: &mut App) -> Self {
        PrintState {
            backstage: None,
            focus: cx.focus_handle(),
            choice: PrintChoice::default(),
            ignore_print_area: false,
            paper_options: Paper::ALL
                .iter()
                .enumerate()
                .map(|(at, paper)| SelectOption::new(at, paper.label()))
                .collect(),
            pages_options: (0..=9)
                .map(|pages| {
                    let label = if pages == 0 {
                        "自动".to_owned()
                    } else {
                        format!("{pages} 页")
                    };
                    SelectOption::new(pages, label)
                })
                .collect(),
            percent_options: PERCENTS
                .iter()
                .map(|percent| SelectOption::new(*percent, format!("{percent}%")))
                .collect(),
        }
    }
}

impl WorkbookWindow {
    fn print_workbook(&mut self, _: &PrintWorkbook, window: &mut Window, cx: &mut Context<Self>) {
        self.open_backstage(BackstagePage::Print, window, cx);
    }

    fn show_backstage(&mut self, _: &OpenBackstage, window: &mut Window, cx: &mut Context<Self>) {
        self.open_backstage(BackstagePage::Open, window, cx);
    }

    pub(super) fn open_backstage(
        &mut self,
        page: BackstagePage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        self.context_menu = None;
        self.print.backstage = Some(page);
        window.focus(&self.print.focus, cx);
        cx.notify();
    }

    /// Back to the sheet.
    pub(super) fn close_backstage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.print_preview.update(cx, |view, _| view.reset());
        if self.print.backstage.take().is_some() {
            self.focus_grid(window, cx);
            cx.notify();
        }
    }

    /// The page setup of the sheet shown.
    pub(super) fn page_setup(&self, cx: &App) -> PageSetup {
        self.sheet_grid(cx).current_sheet().props().page.clone()
    }

    /// Changes the page setup of the sheet shown, in one undoable edit.
    pub(super) fn set_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut PageSetup),
    ) {
        let mut page = self.page_setup(cx);
        change(&mut page);
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let result = book.edit(|tx| tx.set_page_setup(sheet, page));
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()), window, cx);
        }
        cx.notify();
    }

    /// 设置打印区域: the range selected last.
    fn set_print_area(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = to_cell_range(self.grid.read(cx).selection().last());
        self.set_page(window, cx, |page| page.print_area = Some(area));
    }

    /// What 打印 and 导出 take, as the 打印 page's choices say.
    fn print_options(&self, cx: &App) -> PrintOptions {
        let book = self.sheet_grid(cx);
        let what = match self.print.choice {
            PrintChoice::ActiveSheet => PrintWhat::Sheet(book.sheet),
            PrintChoice::Workbook => PrintWhat::Workbook,
            PrintChoice::Selection => {
                let ranges: Vec<CellRange> = self
                    .grid
                    .read(cx)
                    .selection()
                    .ranges()
                    .iter()
                    .map(|range| to_cell_range(*range))
                    .collect();
                PrintWhat::Selection(book.sheet, ranges)
            }
        };
        PrintOptions {
            what,
            ignore_print_area: self.print.ignore_print_area,
        }
    }

    /// The workbook's file name without its extension, for the PDF's.
    fn pdf_stem(&self) -> String {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名工作簿".to_owned())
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
        self.close_backstage(window, cx);
        self.write_pdf(path, true, window, cx);
    }

    /// 导出: a PDF where the person says.
    pub(super) fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(workspace::default_directory);
        let name = format!("{}.pdf", self.pdf_stem());
        let path = cx.prompt_for_new_path(&directory, Some(&name));
        self.close_backstage(window, cx);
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
    /// went; `open` opens it once written.
    pub(super) fn write_pdf(
        &mut self,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let options = self.print_options(cx);
        let fonts = FontBook::new(window.text_system().all_font_names());
        let written = export_workbook_pdf_with(
            &self.sheet_grid(cx).workbook,
            &options,
            &fonts,
            window.text_system(),
        );
        let pdf = match written {
            Ok(pdf) => pdf,
            Err(error) => {
                self.notify(
                    Toast::error(error.to_string()).title("无法打印"),
                    window,
                    cx,
                );
                return;
            }
        };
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

    // ----- 文件 --------------------------------------------------------------

    /// Runs a command from the backstage, going back to the sheet first.
    fn run_from_backstage(
        &mut self,
        command: fn(&mut WorkbookWindow, &mut Window, &mut Context<WorkbookWindow>),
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
        fn command(
            cx: &mut Context<WorkbookWindow>,
            run: fn(&mut WorkbookWindow, &mut Window, &mut Context<WorkbookWindow>),
        ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
            cx.listener(
                move |this: &mut WorkbookWindow, _: &ClickEvent, window, cx| {
                    this.run_from_backstage(run, window, cx)
                },
            )
        }
        let busy = self.busy;
        let book = cx.entity().downgrade();
        let content = match page {
            BackstagePage::New => self.new_page(cx),
            BackstagePage::Open => self.open_page(cx),
            BackstagePage::Print => {
                let options = self.print_options(cx);
                let key = format!("{:?} {options:?}", self.sheet_grid(cx).revision());
                crate::preview::Preview::start(
                    &self.print_preview,
                    key,
                    window,
                    cx,
                    move |this, window, cx| {
                        let fonts = FontBook::new(window.text_system().all_font_names());
                        export_workbook_pdf_with(
                            &this.sheet_grid(cx).workbook,
                            &options,
                            &fonts,
                            window.text_system(),
                        )
                        .map_err(|e| e.to_string())
                    },
                );
                crate::preview::with_settings(self.print_page(cx), &self.print_preview, window)
            }
            BackstagePage::Export => self.export_page(cx),
        };
        Backstage::new("backstage")
            .focus(&self.print.focus)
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
                        this.save_workbook(&SaveWorkbook, window, cx)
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
                        this.save_workbook_as(&SaveWorkbookAs, window, cx)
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
                        let book = &this.sheet_grid(cx).workbook;
                        let mut report = crate::preflight::sheet(book, false);
                        report.include("CSV", crate::preflight::sheet(book, true));
                        report.show(
                            "Excel 文件交换检查",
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
                        this.close_workbook(&CloseWorkbook, window, cx)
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
                    this.print.backstage = Some(page);
                    cx.notify();
                }
            }))
            .on_back(move |window, cx| {
                let _ = book.update(cx, |this, cx| this.close_backstage(window, cx));
            })
            .child(content)
            .into_any_element()
    }

    /// 新建: a blank workbook or document, each in a window of its own.
    fn new_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let book = cx.entity().downgrade();
        crate::start::new_buttons(
            cx,
            Some(crate::start::NewKind::Workbook),
            move |kind, window, cx| {
                let _ = book.update(cx, |this, cx| this.close_backstage(window, cx));
                crate::start::open_new(kind, cx);
            },
        )
        .into_any_element()
    }

    /// 打开: 浏览, and the files used lately.
    fn open_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, ink, border) = (theme.muted_foreground, theme.foreground, theme.border);
        let rows: Vec<AnyElement> = crate::start::RecentShown::listed(cx)
            .iter()
            .map(|shown| {
                let (open, remove) = (shown.path.clone(), shown.path.clone());
                crate::start::recent_row(
                    shown,
                    (muted, ink),
                    false,
                    crate::start::pin_button(shown, cx, |_, _| {}),
                    cx.listener(move |this, _, window, cx| {
                        this.close_backstage(window, cx);
                        super::open_file(open.clone(), cx);
                    }),
                    cx.listener(move |_, _, _, cx| {
                        crate::state::update(cx, |state| state.forget(&remove));
                        cx.notify();
                    }),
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
                        this.close_backstage(window, cx);
                        this.open_file(&OpenFile, window, cx);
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
                                .py_3()
                                .text_color(muted)
                                .child("最近没有打开过文件。点“浏览”从文件夹里打开一个。"),
                        )
                    })
                    .children(rows),
            )
            .into_any_element()
    }

    /// The settings 打印 and 导出 share, in groups with a heading each:
    /// what to print, the print area, and the active sheet's orientation,
    /// paper and scale. `export` words them for 导出.
    fn print_settings(&self, export: bool, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page_setup(cx);
        let choice = CHOICES
            .iter()
            .position(|(choice, _)| *choice == self.print.choice)
            .unwrap_or(0);
        let fit = FITS.iter().position(|(scale, _)| *scale == page.scale);
        let paper = Paper::ALL.iter().position(|paper| *paper == page.paper);
        let muted = cx.theme().muted_foreground;
        let label = |text: &'static str| div().text_sm().text_color(muted).child(text);
        let group = |heading: &'static str| v_flex().gap_2().items_start().child(label(heading));
        let what = group(if export {
            "导出哪些内容"
        } else {
            "打印哪些内容"
        })
        .child(
            CHOICES
                .iter()
                .fold(Segmented::new("print-what"), |choices, (_, label)| {
                    choices.child(if export {
                        label.replacen("打印", "导出", 1)
                    } else {
                        (*label).to_owned()
                    })
                })
                .selected_index(choice)
                .on_click(cx.listener(|this, at: &usize, _, cx| {
                    this.print.choice = CHOICES[*at].0;
                    cx.notify();
                })),
        )
        .child(
            Checkbox::new("ignore-print-area")
                .label("忽略打印区域")
                .checked(self.print.ignore_print_area)
                .on_click(cx.listener(|this, on: &bool, _, cx| {
                    this.print.ignore_print_area = *on;
                    cx.notify();
                })),
        );
        let orientation = group("方向").child(
            Segmented::new("print-orientation")
                .child("纵向")
                .child("横向")
                .selected_index(usize::from(page.landscape))
                .on_click(cx.listener(|this, at: &usize, window, cx| {
                    let landscape = *at == 1;
                    this.set_page(window, cx, |page| page.landscape = landscape);
                })),
        );
        let paper = group("纸张").child(
            div().w(rems(18.)).child(
                Select::new("print-paper", self.print.paper_options.clone())
                    .selected(paper)
                    .accessibility_label("纸张")
                    .on_change(cx.listener(|this, at: &usize, window, cx| {
                        let paper = Paper::ALL[*at];
                        this.set_page(window, cx, |page| page.paper = paper);
                    })),
            ),
        );
        let scale = group("缩放")
            .child(
                FITS.iter()
                    .fold(Segmented::new("print-fit"), |choices, (_, label)| {
                        choices.child(*label)
                    })
                    .when_some(fit, |choices, fit| choices.selected_index(fit))
                    .when(fit.is_none(), |choices| choices.unselected())
                    .on_click(cx.listener(|this, at: &usize, window, cx| {
                        let scale = FITS[*at].0;
                        this.set_page(window, cx, |page| page.scale = scale);
                    })),
            )
            .when(fit.is_none(), |group| {
                group.child(label(match page.scale {
                    PageScale::Percent(_) => "自定义缩放：见“页面布局”的缩放比例",
                    PageScale::FitTo { .. } => "自定义缩放：见“页面布局”的宽度和高度",
                }))
            });
        v_flex()
            .gap_5()
            .items_start()
            .child(div().text_size(HEADING).child("设置"))
            .child(what)
            .child(orientation)
            .child(paper)
            .child(scale)
            .child(label("方向、纸张和缩放只改当前工作表。"))
            .into_any_element()
    }

    /// 打印: the settings, and printing by way of a PDF.
    fn print_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_5()
            .max_w(rems(44.))
            .items_start()
            .child(
                Button::new("print-now")
                    .primary()
                    .icon(IconName::Printer)
                    .label("打印")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.print_now(window, cx))),
            )
            .child(self.print_settings(false, cx))
            .child(div().text_color(muted).child(
                "Kernova 先把工作簿生成 PDF，再用系统的 PDF 阅读器打开。在阅读器的打印对话框里选择打印机、份数和页码范围。",
            ))
            .into_any_element()
    }

    /// 导出: a PDF, with the same settings as 打印.
    fn export_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_5()
            .max_w(rems(44.))
            .items_start()
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_size(HEADING).child("创建 PDF 文档"))
                    .child(crate::start::bullet_list(
                        &[
                            "保留格式、边框和合并的单元格",
                            "内容不容易被改动",
                            "在任何设备上看起来都一样",
                        ],
                        muted,
                    )),
            )
            .child(self.print_settings(true, cx))
            .child(
                Button::new("export-pdf")
                    .primary()
                    .icon(IconName::FileOutput)
                    .label("创建 PDF")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.export_pdf(window, cx))),
            )
            .into_any_element()
    }

    // ----- 页面布局 ------------------------------------------------------------

    /// 页面布局's groups: 页面设置, 调整为合适大小 and 工作表选项.
    pub(super) fn page_layout_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let page = self.page_setup(cx);
        let book = cx.entity().downgrade();
        let menu_button =
            |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
                Button::new(id)
                    .ghost()
                    .compact()
                    .icon(icon)
                    .label(label)
                    .tooltip(tip)
            };
        let orientation = {
            let book = book.clone();
            menu_button(
                "orientation",
                IconName::RectangleVertical,
                "纸张方向",
                "纸张方向：纵向或横向",
            )
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, landscape: bool| {
                    let book = book.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| {
                            this.set_page(window, cx, |page| page.landscape = landscape)
                        });
                    })
                };
                menu.item(item("纵向", false)).item(item("横向", true))
            })
        };
        let paper = {
            let book = book.clone();
            menu_button("paper", IconName::File, "纸张大小", "纸张大小").dropdown_menu(
                move |menu, _, _| {
                    Paper::ALL.iter().fold(menu, |menu, paper| {
                        let book = book.clone();
                        let paper = *paper;
                        menu.item(MenuItem::new(paper.label()).on_click(move |_, window, cx| {
                            let _ = book.update(cx, |this, cx| {
                                this.set_page(window, cx, |page| page.paper = paper)
                            });
                        }))
                    })
                },
            )
        };
        let area = {
            let book = book.clone();
            menu_button(
                "print-area",
                IconName::Printer,
                "打印区域",
                "打印区域：只打印选中的区域",
            )
            .dropdown_menu(move |menu, _, _| {
                let set = {
                    let book = book.clone();
                    MenuItem::new("设置打印区域").on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.set_print_area(window, cx));
                    })
                };
                let clear = {
                    let book = book.clone();
                    MenuItem::new("取消打印区域").on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| {
                            this.set_page(window, cx, |page| page.print_area = None)
                        });
                    })
                };
                menu.item(set).item(clear)
            })
        };
        let (wide, tall, percent) = match page.scale {
            PageScale::FitTo { wide, tall } => (wide, tall, None),
            PageScale::Percent(percent) => (0, 0, Some(percent)),
        };
        let pages = |id: &'static str, said: &'static str, now: u32, wide: bool| {
            Select::new(id, self.print.pages_options.clone())
                .size(SelectSize::Compact)
                .selected(Some(now))
                .accessibility_label(said)
                .on_change(cx.listener(move |this, pages: &u32, window, cx| {
                    let pages = *pages;
                    this.set_page(window, cx, |page| {
                        let (mut w, mut t) = match page.scale {
                            PageScale::FitTo { wide, tall } => (wide, tall),
                            PageScale::Percent(_) => (0, 0),
                        };
                        if wide {
                            w = pages;
                        } else {
                            t = pages;
                        }
                        page.scale = if w == 0 && t == 0 {
                            PageScale::Percent(100)
                        } else {
                            PageScale::FitTo { wide: w, tall: t }
                        };
                    })
                }))
        };
        let row = |label: &'static str, control: AnyElement| {
            h_flex()
                .gap_2()
                .child(div().w(rems(4.)).text_sm().child(label))
                .child(div().w(rems(6.)).child(control))
        };
        let fit_group = RibbonGroup::new("fit", "调整为合适大小")
            .icon(IconName::Percent)
            .fold_order(2)
            .child(
                ribbon_rows()
                    .child(row(
                        "宽度",
                        pages("fit-wide", "宽度", wide, true).into_any_element(),
                    ))
                    .child(row(
                        "高度",
                        pages("fit-tall", "高度", tall, false).into_any_element(),
                    ))
                    .child(row(
                        "缩放比例",
                        Select::new("scale-percent", self.print.percent_options.clone())
                            .size(SelectSize::Compact)
                            .selected(percent)
                            .shown_text(percent.map_or("—".to_owned(), |p| format!("{p}%")))
                            .disabled(percent.is_none())
                            .accessibility_label("缩放比例")
                            .on_change(cx.listener(|this, percent: &u16, window, cx| {
                                let percent = *percent;
                                this.set_page(window, cx, |page| {
                                    page.scale = PageScale::Percent(percent)
                                });
                            }))
                            .into_any_element(),
                    )),
            );
        let options_group = RibbonGroup::new("sheet-options", "工作表选项")
            .icon(IconName::Grid3x3)
            .fold_order(1)
            .child(
                ribbon_rows().child(div().text_sm().child("网格线")).child(
                    Checkbox::new("print-gridlines")
                        .label("打印")
                        .checked(page.gridlines)
                        .on_click(cx.listener(|this, on: &bool, window, cx| {
                            let on = *on;
                            this.set_page(window, cx, |page| page.gridlines = on);
                        })),
                ),
            );
        vec![
            RibbonGroup::new("page-setup", "页面设置")
                .icon(IconName::Printer)
                .fold_order(3)
                .child(
                    ribbon_rows()
                        .child(ribbon_row().child(orientation))
                        .child(ribbon_row().child(paper))
                        .child(ribbon_row().child(area)),
                ),
            fit_group,
            options_group,
        ]
    }

    pub(super) fn print_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::print_workbook))
            .on_action(cx.listener(Self::show_backstage))
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new(key("cmd-p", "ctrl-p"), PrintWorkbook, context),
        KeyBinding::new(key("cmd-o", "ctrl-o"), OpenBackstage, context),
    ]);
}
