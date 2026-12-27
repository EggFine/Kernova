//! 布局: 页面设置, as Word has it: margins, orientation, paper and breaks,
//! and its launcher for the 页面设置 dialog.

use super::group;
use crate::workspace::page_setup::cm_text;
use crate::workspace::{EditPageSetup, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_document::{Margins, PageSetup, PaperSize, SectionStart};
use kernova_editor::Editor;
use neo_ui::ribbon::{RibbonButton, RibbonGroup};
use neo_ui::{DropdownMenu as _, Menu, MenuItem};

/// One of Word's margin presets: top, bottom, left and right in points,
/// whole inches and their halves and quarters as Word defines them, and
/// the centimetres its gallery shows for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::workspace) struct MarginPreset {
    pub(in crate::workspace) name: &'static str,
    pub(in crate::workspace) top: f32,
    pub(in crate::workspace) bottom: f32,
    pub(in crate::workspace) left: f32,
    pub(in crate::workspace) right: f32,
    /// The gallery's line: Word's own, which rounds 1.25 inches to 3.18
    /// cm though its page setup shows 3.17.
    shown: [&'static str; 4],
}

/// Word's 常规, 窄, 中等 and 宽, as Chinese Word lists them. 常规 is what a
/// new document has.
pub(in crate::workspace) const MARGIN_PRESETS: [MarginPreset; 4] = [
    MarginPreset {
        name: "常规",
        top: 72.0,
        bottom: 72.0,
        left: 90.0,
        right: 90.0,
        shown: ["2.54", "2.54", "3.18", "3.18"],
    },
    MarginPreset {
        name: "窄",
        top: 36.0,
        bottom: 36.0,
        left: 36.0,
        right: 36.0,
        shown: ["1.27", "1.27", "1.27", "1.27"],
    },
    MarginPreset {
        name: "中等",
        top: 72.0,
        bottom: 72.0,
        left: 54.0,
        right: 54.0,
        shown: ["2.54", "2.54", "1.91", "1.91"],
    },
    MarginPreset {
        name: "宽",
        top: 72.0,
        bottom: 72.0,
        left: 144.0,
        right: 144.0,
        shown: ["2.54", "2.54", "5.08", "5.08"],
    },
];

impl MarginPreset {
    /// The page with these margins; the header's and footer's distances
    /// from the edge stay.
    pub(in crate::workspace) fn apply(&self, page: PageSetup) -> PageSetup {
        PageSetup {
            margins: Margins {
                top: self.top,
                bottom: self.bottom,
                left: self.left,
                right: self.right,
                ..page.margins
            },
            ..page
        }
    }

    /// Whether the page's margins are these, to the twip Word keeps them in.
    pub(in crate::workspace) fn matches(&self, page: &PageSetup) -> bool {
        let close = |points: f32, preset: f32| (points - preset).abs() < 0.05;
        let m = page.margins;
        close(m.top, self.top)
            && close(m.bottom, self.bottom)
            && close(m.left, self.left)
            && close(m.right, self.right)
    }

    /// The menu's line: its name and its margins, as Word's gallery shows
    /// them.
    fn label(&self) -> String {
        let [top, bottom, left, right] = self.shown;
        format!(
            "{}　上: {top} 厘米 下: {bottom} 厘米 左: {left} 厘米 右: {right} 厘米",
            self.name
        )
    }
}

/// 分节符's rows: where the text after the break goes on, and Word's words
/// for it.
const SECTION_BREAKS: [(SectionStart, &str, &str); 4] = [
    (
        SectionStart::NextPage,
        "下一页",
        "新的一节从下一页开始，可以有自己的纸张方向和页眉页脚",
    ),
    (
        SectionStart::Continuous,
        "连续",
        "新的一节在同一页上接着开始",
    ),
    (
        SectionStart::EvenPage,
        "偶数页",
        "新的一节从下一个偶数页开始",
    ),
    (
        SectionStart::OddPage,
        "奇数页",
        "新的一节从下一个奇数页开始，如书里新的一章",
    ),
];

/// What an item of 分隔符's menu does.
type Break = Box<dyn Fn(&mut Editor, &mut Window, &mut Context<Editor>)>;

/// 分隔符's menu.
fn breaks_menu(menu: Menu, editor: &Entity<Editor>, cx: &App) -> Menu {
    let item = |label: &'static str, about: &'static str, run: Break| {
        let editor = editor.clone();
        MenuItem::new(label)
            .description(about)
            .on_click(move |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    run(editor, window, cx);
                    window.focus(&editor.focus_handle(cx), cx);
                })
            })
    };
    let (in_text, can_end) = {
        let editor = editor.read(cx);
        (
            !editor.is_editing_page_text(),
            editor.can_insert_section_break(),
        )
    };
    let page_break = item(
        "分页符",
        "后面的文字从下一页开始 (Ctrl+Enter)",
        Box::new(|editor, window, cx| editor.insert_page_break_action(window, cx)),
    );
    let menu = menu
        .label("分页符")
        .item(page_break.disabled(!in_text))
        .separator()
        .label("分节符");
    SECTION_BREAKS
        .iter()
        .fold(menu, |menu, (start, label, about)| {
            let start = *start;
            let run = Box::new(
                move |editor: &mut Editor, window: &mut Window, cx: &mut Context<Editor>| {
                    editor.insert_section_break(start, window, cx)
                },
            );
            menu.item(item(label, about, run).disabled(!can_end))
        })
}

/// A paper's line in the 纸张大小 menu: its name and its size.
fn paper_label(paper: &PaperSize) -> String {
    format!(
        "{}　{} 厘米 × {} 厘米",
        paper.name(),
        cm_text(paper.width()),
        cm_text(paper.height())
    )
}

impl Workspace {
    pub(super) fn layout_groups(&mut self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        // The section's the cursor is in, as in Word.
        let page = self.editor.read(cx).page_settings().page;
        let editor = self.editor.clone();
        let workspace = cx.entity().downgrade();
        let set_page = move |change: Box<dyn Fn(PageSetup) -> PageSetup>| {
            let editor = editor.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| {
                    editor.change_page(&change, window, cx);
                    window.focus(&editor.focus_handle(cx), cx);
                });
            }
        };
        let open_dialog = {
            let workspace = workspace.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = workspace.update(cx, |this, cx| {
                    this.edit_page_setup(&EditPageSetup, window, cx)
                });
            }
        };

        let margins = {
            let set_page = set_page.clone();
            let open_dialog = open_dialog.clone();
            RibbonButton::new("margins", IconName::Proportions, "页边距")
                .caret()
                .tooltip("调整页边距")
                .dropdown_menu(move |menu, _, _| {
                    let menu = MARGIN_PRESETS.iter().fold(menu, |menu, preset| {
                        let preset = *preset;
                        menu.item(
                            MenuItem::new(preset.label())
                                .checked(preset.matches(&page))
                                .on_click(set_page(Box::new(move |page| preset.apply(page)))),
                        )
                    });
                    menu.separator()
                        .item(MenuItem::new("自定义页边距…").on_click(open_dialog.clone()))
                })
        };
        let orientation = {
            let set_page = set_page.clone();
            RibbonButton::new("orientation", IconName::RectangleVertical, "纸张方向")
                .caret()
                .tooltip("更改页面方向")
                .dropdown_menu(move |menu, _, _| {
                    menu.item(
                        MenuItem::new("纵向")
                            .checked(!page.is_landscape())
                            .on_click(set_page(Box::new(|page| page.with_landscape(false)))),
                    )
                    .item(
                        MenuItem::new("横向")
                            .checked(page.is_landscape())
                            .on_click(set_page(Box::new(|page| page.with_landscape(true)))),
                    )
                })
        };
        let size = {
            let set_page = set_page.clone();
            let open_dialog = open_dialog.clone();
            RibbonButton::new("paper-size", IconName::File, "纸张大小")
                .caret()
                .tooltip("选择页面大小")
                .dropdown_menu(move |menu, _, _| {
                    let current = page.paper_size();
                    let menu = PaperSize::ALL.iter().fold(menu, |menu, paper| {
                        let paper = *paper;
                        menu.item(
                            MenuItem::new(paper_label(&paper))
                                .checked(current == Some(paper))
                                .on_click(set_page(Box::new(move |page| page.with_paper(paper)))),
                        )
                    });
                    menu.separator()
                        .item(MenuItem::new("其他纸张大小…").on_click(open_dialog.clone()))
                })
        };
        let breaks = {
            let editor = self.editor.clone();
            RibbonButton::new("breaks", IconName::SeparatorHorizontal, "分隔符")
                .caret()
                .tooltip("插入分页符和分节符")
                .dropdown_menu(move |menu, _, cx| breaks_menu(menu, &editor, cx))
        };
        vec![
            group("page-setup", "页面设置", IconName::Proportions)
                .launcher("页面设置", open_dialog)
                .child(margins)
                .child(orientation)
                .child(size)
                .child(breaks),
            design(self.editor.downgrade()),
        ]
    }
}

fn design(editor: WeakEntity<Editor>) -> RibbonGroup {
    use kernova_document::Watermark;
    let mut group = group("paper-design", "页面背景", IconName::Proportions);
    for (index, (id, label)) in [
        ("mark", "水印"),
        ("background", "页面颜色"),
        ("frame", "页面边框"),
    ]
    .into_iter()
    .enumerate()
    {
        let editor = editor.clone();
        group = group.child(
            RibbonButton::new(id, IconName::Proportions, label)
                .caret()
                .dropdown_menu(move |menu, _, _| {
                    let labels = match index {
                        0 => ["无水印", "草稿", "机密", "样本"],
                        1 => ["无颜色", "浅米色", "浅绿色", "浅蓝色"],
                        _ => ["无边框", "墨黑色", "青绿色", "深蓝色"],
                    };
                    labels.into_iter().enumerate().fold(menu, |m, (n, text)| {
                        let e = editor.clone();
                        m.item(MenuItem::new(text).on_click(move |_, w, cx| {
                            let _ = e.update(cx, |e, cx| {
                                e.design_paper(
                                    |p| match index {
                                        0 => {
                                            p.watermark = [
                                                None,
                                                Some(Watermark::Draft),
                                                Some(Watermark::Confidential),
                                                Some(Watermark::Sample),
                                            ][n]
                                        }
                                        1 => {
                                            p.background = [
                                                None,
                                                Some(0xfff8e8),
                                                Some(0xe9f6ec),
                                                Some(0xeaf4ff),
                                            ][n]
                                        }
                                        _ => {
                                            p.border = [
                                                None,
                                                Some(0x21262d),
                                                Some(0x007c80),
                                                Some(0x173468),
                                            ][n]
                                        }
                                    },
                                    w,
                                    cx,
                                )
                            });
                        }))
                    })
                }),
        );
    }
    group
}
